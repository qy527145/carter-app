//! 原始报文捕获。
//!
//! 需求 4 的落点：对话里的某条内容，要能查到产生它的那次 HTTP 请求的**原始报文**。
//!
//! ## 为什么是 JSONL 而不是 SQLite
//!
//! 数据天然按会话分片（一次会话的所有交换在一个文件里），查询只有两种：
//! 「按会话取全部」和「按 id 取一条」。对这两种查询，扫描一个文件与走一次索引
//! 没有可感差异，而换来的好处很实在：零额外依赖，且文件能直接用文本工具看 ——
//! 排障时最想做的事就是拿编辑器打开它。
//!
//! ## 存的是什么
//!
//! 钩子拿到的 `HttpRequest.body` 就是**最终要发出去的字节**，所以存下来的是真原始报文，
//! 不是归一化视图。流式响应逐块拼起来（网络块，不是 SSE 帧 —— 帧边界不保证与块边界
//! 对齐，但两者都保留下来，界面按行切一下就是帧）。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use llm_adapt_core::{Bytes, HttpRequest, RawHttpResponse, RequestHook};
use serde::{Deserialize, Serialize};

/// 一次完整的 HTTP 交换。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExchangeRecord {
    pub id: String,
    pub ts: u64,
    /// 发起顺序（进程内单调）。`ts` 只到毫秒，并发请求会撞同一个数；
    /// 列表按「发起先后」排时用它做同毫秒的次序。老记录里没有（当作 0）。
    #[serde(default)]
    pub seq: u64,
    /// 归属：哪条对话的哪一轮。没有会话（一次性调用）时为 None。
    pub meta: Option<llm_adapt_core::RequestMeta>,

    pub method: String,
    pub url: String,
    /// 这次交换说的是哪个线协议（`anthropic` / `openai_chat` / `openai_responses`）。
    ///
    /// 存的是**最终字节**，把字节解回内容块必须知道按哪套语法解 —— 而 URL 反推
    /// 不可靠（自建镜像换个路径就猜错）。会话建起来时从渠道配置里取，回填给钩子。
    /// 老记录里没有这个字段（`None`），界面按 URL 兜底。
    #[serde(default)]
    pub protocol: Option<String>,
    /// 这次请求走的**上游渠道**（配置里 `[providers.X]` 的 X）。
    ///
    /// 同一个模型可以同时配在多个渠道上（官方源、中转、自建镜像），而 URL 未必
    /// 分得出来 —— 很多中转把域名配得和官方一样。排障时第一个要问的就是
    /// 「这条走的是哪个渠道」，所以解析 provider 时回填给钩子，跟着报文一起存。
    ///
    /// 与 `protocol` 同理，老记录里没有这个字段（`None`），界面按「未知」处理。
    #[serde(default)]
    pub channel: Option<String>,
    /// 本地模型引用（`provider/model`，如 `ws/sonnet`）。
    ///
    /// 不用请求体里的 `model`：那是下发给上游的 `api_name`，与用户配置里的块名
    /// 不一定相同（`api_name` 可以覆盖），换了就对不回配置。
    #[serde(default)]
    pub model: Option<String>,
    pub request_headers: Vec<(String, String)>,
    /// 原始请求体（UTF-8 文本；非 UTF-8 时给一段占位说明）。
    pub request_body: String,

    /// 非流式的响应状态与正文；流式时为 None / 空（正文在 `stream_frames`）。
    pub status: Option<u16>,
    pub response_headers: Vec<(String, String)>,
    pub response_body: String,
    /// 流式响应收到的原始字节块（按到达顺序）。
    pub stream_frames: Vec<String>,
    /// 上游在流里报的错（如果有）。
    pub stream_error: Option<String>,

    /// 首字节耗时（毫秒）。流式：接到第一块的时间；非流式：整个响应到达的时间。
    pub ttfb_ms: Option<u128>,
    /// 总耗时（毫秒）。流式在流结束时填。
    pub total_ms: Option<u128>,
}

/// 列表用的轻量投影：**不带**请求体与响应帧。
///
/// 一条流式交换的帧加起来可能几 MB，而列表在面板打开时每秒刷新一次 ——
/// 每次都把完整记录读一遍、拼一遍，面板一开就卡。摘要由
/// [`CaptureStore::briefs`] 增量维护，第一次查询后不再碰文件。
#[derive(Debug, Clone, Serialize)]
pub struct ExchangeBrief {
    pub id: String,
    pub ts: u64,
    /// 发起顺序，与 [`ExchangeRecord::seq`] 同一个数。
    pub seq: u64,
    pub meta: Option<llm_adapt_core::RequestMeta>,
    pub method: String,
    pub url: String,
    pub protocol: Option<String>,
    pub channel: Option<String>,
    pub model: Option<String>,
    pub status: Option<u16>,
    pub ttfb_ms: Option<u128>,
    pub total_ms: Option<u128>,
    pub frame_count: usize,
}

impl ExchangeRecord {
    pub fn brief(&self) -> ExchangeBrief {
        ExchangeBrief {
            id: self.id.clone(),
            ts: self.ts,
            seq: self.seq,
            meta: self.meta.clone(),
            method: self.method.clone(),
            url: self.url.clone(),
            protocol: self.protocol.clone(),
            channel: self.channel.clone(),
            model: self.model.clone(),
            status: self.status,
            ttfb_ms: self.ttfb_ms,
            total_ms: self.total_ms,
            frame_count: self.stream_frames.len(),
        }
    }
}

/// 抓包占用：几个文件、多少字节。也用作「清理掉了多少」的回执。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct CaptureUsage {
    pub files: usize,
    pub bytes: u64,
}

/// 进行中的交换。
struct Pending {
    rec: ExchangeRecord,
    started: Instant,
    first_chunk_at: Option<Instant>,
    /// 开始顺序。pending 存在 HashMap 里，取出来要按发起先后排 ——
    /// `ts` 只到毫秒，并发请求会撞。
    seq: u64,
    /// 建档的钩子。钩子被丢弃（换模型、关会话）时把它的孤儿清掉 ——
    /// 否则一条没等到收尾的回调会永远挂在列表里显示「进行中」。
    owner: u64,
}

/// 解析 provider 时回填给钩子的「这条请求走的是谁」。
#[derive(Debug, Clone, Default)]
struct Route {
    protocol: Option<String>,
    channel: Option<String>,
    model: Option<String>,
}

/// id 的前缀：启动毫秒 × 1000 + 进程内实例序号。
///
/// 只用启动时刻不够 —— 同一毫秒里建两个仓库（测试里模拟「重启」就是这种情形，
/// 应用里也有「关掉再开」的路径）会拿到同一个前缀，id 又撞回一起。低三位留给
/// 实例序号，撞车余地只剩「同一毫秒建 1000 个仓库」，那已经不现实了。
fn boot_token() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed) % 1000;
    crate::protocol::now_ms()
        .saturating_mul(1000)
        .saturating_add(n)
}

/// 按会话分文件的报文仓库。
pub struct CaptureStore {
    root: PathBuf,
    /// 进行中的交换。
    ///
    /// 放在**仓库**里而不是钩子里：钩子是按 provider 建的（换模型就换一个），
    /// 而界面问的是「这条会话现在有哪些请求在跑」—— 那是跨钩子的问题。
    ///
    /// 有了它，请求一发出（`before_request` 就已经知道 URL、渠道、模型、请求体）
    /// 就能被列表看见，不必等响应收完。
    pending: Mutex<HashMap<String, Pending>>,
    /// 全局递增序号。同样因为会同时存在多个钩子：各自从 0 数，id 会撞车，
    /// 而界面拿 id 来选中一条报文。
    seq: AtomicU64,
    /// 本仓库的 id 前缀（见 [`boot_token`]）。id 要带上它：`seq` 每次启动从 0 数，
    /// 而抓包文件是按会话**追加**的 —— 不带的话重启后新写的 `x0` 与上次的 `x0`
    /// 同名，界面按 id 选中会打开另一条，列表的行也会被 React 当成同一条复用。
    boot: u64,
    /// 各会话已完成交换的摘要，首次查询时从文件建一次、之后随收尾增量追加。
    briefs: Mutex<HashMap<String, Vec<ExchangeBrief>>>,
}

impl CaptureStore {
    pub fn open(root: PathBuf) -> Self {
        Self {
            root,
            pending: Mutex::new(HashMap::new()),
            seq: AtomicU64::new(0),
            boot: boot_token(),
            briefs: Mutex::new(HashMap::new()),
        }
    }

    /// `~/.carter-app/captures`。
    pub fn default_root() -> PathBuf {
        crate::paths::captures_dir()
    }

    fn path_for(&self, session_id: &str) -> PathBuf {
        // 会话 id 是 uuid，但外部写入不该能靠 `../` 逃出这个目录。
        let safe: String = session_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.root.join(format!("{safe}.jsonl"))
    }

    fn append(&self, session_id: &str, rec: &ExchangeRecord) {
        if std::fs::create_dir_all(&self.root).is_err() {
            return;
        }
        let Ok(line) = serde_json::to_string(rec) else {
            return;
        };
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path_for(session_id))
        {
            let _ = writeln!(f, "{line}");
        }
    }

    /// 某个会话的全部交换，按写入（收尾）顺序。
    ///
    /// 老版本的 id 是进程内序号（`x0`、`x1`…），重启后从 0 重数，同一个文件里
    /// 会出现重复 id。文件顺序是稳定的，所以按出现顺序给后几条补个后缀 ——
    /// 视图里的 id 唯一了，`briefs()` 与 `get()` 也就指向同一条。
    pub fn load(&self, session_id: &str) -> Vec<ExchangeRecord> {
        let Ok(raw) = std::fs::read_to_string(self.path_for(session_id)) else {
            return Vec::new();
        };
        let mut seen: HashMap<String, u32> = HashMap::new();
        raw.lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str::<ExchangeRecord>(l).ok())
            .map(|mut r| {
                let n = seen.entry(r.id.clone()).or_insert(0);
                *n += 1;
                if *n > 1 {
                    r.id = format!("{}#{}", r.id, n);
                }
                r
            })
            .collect()
    }

    /// 某个会话已完成交换的摘要（不含正文），按写入顺序。
    ///
    /// 第一次会解析一遍文件，之后一直走内存 —— 面板打开期间每秒轮询一次，
    /// 不能每次都把几 MB 的帧重新解出来。
    pub fn briefs(&self, session_id: &str) -> Vec<ExchangeBrief> {
        let mut cache = self.briefs.lock().unwrap();
        if let Some(list) = cache.get(session_id) {
            return list.clone();
        }
        let list: Vec<ExchangeBrief> = self.load(session_id).iter().map(|r| r.brief()).collect();
        cache.insert(session_id.to_string(), list.clone());
        list
    }

    pub fn get(&self, session_id: &str, id: &str) -> Option<ExchangeRecord> {
        // 进行中的也要能取到：点开一条还在跑的请求，请求体、渠道、模型现在就有，
        // 响应部分随轮询慢慢长出来。
        if let Some(rec) = self
            .pending
            .lock()
            .unwrap()
            .values()
            .find(|p| {
                p.rec.id == id
                    && p.rec.meta.as_ref().and_then(|m| m.session_id.as_deref()) == Some(session_id)
            })
            .map(|p| p.rec.clone())
        {
            return Some(rec);
        }
        self.load(session_id).into_iter().find(|r| r.id == id)
    }

    /// 某个会话**进行中**的交换摘要，按发起顺序。
    ///
    /// 返回摘要而不是完整记录：列表每秒取一次，而进行中的流帧正在长，
    /// 没必要每秒把它整个复制一遍（详情走 `get`）。
    pub fn active_briefs(&self, session_id: &str) -> Vec<ExchangeBrief> {
        let mut items: Vec<(u64, ExchangeBrief)> = self
            .pending
            .lock()
            .unwrap()
            .values()
            .filter(|p| {
                p.rec.meta.as_ref().and_then(|m| m.session_id.as_deref()) == Some(session_id)
            })
            .map(|p| (p.seq, p.rec.brief()))
            .collect();
        // HashMap 无序，而列表是给人按时间看的。
        items.sort_by_key(|(seq, _)| *seq);
        items.into_iter().map(|(_, brief)| brief).collect()
    }

    /// 列表要的那份视图：已完成的 + 进行中的，按**发起顺序**排好。
    ///
    /// 不能直接用 [`CaptureStore::briefs`] 的顺序：记录是响应收尾时才追加的，
    /// 文件里是**完成顺序** —— 先发出去的长请求会排在后发的短请求后面，起标题、
    /// 记忆建议这类旁路请求则会插进主对话中间，看起来像「顺序乱了」。发起时刻
    /// （`ts`）在请求发出的那一刻就定了，所以排序键用它；同毫秒的并发靠 `seq`。
    ///
    /// 进行中也并进来按同一把尺子排，而不是钉在末尾：一条还在流的请求插在
    /// 它发起的位置上，收尾之后原地不动，列表不会跳。
    ///
    /// 返回 `(摘要, 是否进行中)`。
    pub fn listing(&self, session_id: &str) -> Vec<(ExchangeBrief, bool)> {
        let active = self.active_briefs(session_id);
        let active_ids: std::collections::HashSet<String> =
            active.iter().map(|b| b.id.clone()).collect();
        let mut out: Vec<(ExchangeBrief, bool)> = self
            .briefs(session_id)
            .into_iter()
            // 一条交换恰好在两次读取之间收尾时会同时出现在两处 —— 按 id 去重，
            // 留进行中那份（它还带着最新的帧数）。
            .filter(|b| !active_ids.contains(&b.id))
            .map(|b| (b, false))
            .collect();
        out.extend(active.into_iter().map(|b| (b, true)));
        out.sort_by_key(|(b, _)| (b.ts, b.seq));
        out
    }

    /// 磁盘上的抓包文件（只认根目录下的 `*.jsonl`，别的东西不是我们写的）。
    fn files(&self) -> Vec<(PathBuf, u64)> {
        let Ok(dir) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        dir.filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                meta.is_file().then(|| (e.path(), meta.len()))
            })
            .collect()
    }

    /// 抓包一共占了多少盘。
    ///
    /// 抓的是**原始报文**：每次请求都带着完整的上下文，长会话一条就能攒到上 GB，
    /// 而这份数据只追加、不随会话压缩变小 —— 所以得让用户看得见它有多大。
    pub fn usage(&self) -> CaptureUsage {
        let files = self.files();
        CaptureUsage {
            files: files.len(),
            bytes: files.iter().map(|(_, n)| n).sum(),
        }
    }

    /// 自动清理的默认策略：保留最近 14 天，总量封顶 2 GiB。
    ///
    /// 抓包是只追加的，没有上限时它会把用户的盘慢慢吃满 —— 而它只是排障材料，
    /// 不是用户产出的内容，不该值得无限保留。两个上限都从「最近用过」这一端
    /// 保留：先按时间删过期的，再按总量从最旧的删起。
    pub const KEEP_DAYS: u64 = 14;
    pub const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

    /// 按「保留天数 + 总量上限」清一次过期抓包，返回清掉了多少。
    ///
    /// `keep_days = 0` 表示不按时间删（只按总量）。正在进行的交换不受影响，
    /// 与 [`Self::clear`] 一致。
    pub fn prune(&self, keep_days: u64, max_bytes: u64) -> CaptureUsage {
        self.prune_at(keep_days, max_bytes, std::time::SystemTime::now())
    }

    /// [`Self::prune`] 的实现，`now` 显式传入 —— 测试用它把「当前时间」往后挪，
    /// 不必去改文件的修改时间（那要额外依赖，而且各平台写法不一）。
    fn prune_at(
        &self,
        keep_days: u64,
        max_bytes: u64,
        now: std::time::SystemTime,
    ) -> CaptureUsage {
        let Ok(dir) = std::fs::read_dir(&self.root) else {
            return CaptureUsage::default();
        };
        let mut entries: Vec<(PathBuf, u64, std::time::SystemTime)> = dir
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                if !meta.is_file() {
                    return None;
                }
                let at = meta.modified().ok()?;
                Some((e.path(), meta.len(), at))
            })
            .collect();

        let cutoff = (keep_days > 0)
            .then(|| now.checked_sub(std::time::Duration::from_secs(keep_days * 86_400)))
            .flatten();

        let mut freed = CaptureUsage::default();
        let mut removed: Vec<String> = Vec::new();
        let mut kept: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
        for (path, bytes, at) in entries.drain(..) {
            // 时间删的优先级最高：过期的不再参与总量计算。
            if cutoff.is_some_and(|c| at < c) {
                if std::fs::remove_file(&path).is_ok() {
                    freed.files += 1;
                    freed.bytes += bytes;
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        removed.push(stem.to_string());
                    }
                }
            } else {
                kept.push((path, bytes, at));
            }
        }

        // 总量还超：从最旧的开始删，直到回到上限以内。
        kept.sort_by_key(|(_, _, at)| *at);
        let mut total: u64 = kept.iter().map(|(_, b, _)| *b).sum();
        for (path, bytes, _) in kept {
            if total <= max_bytes {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= bytes;
                freed.files += 1;
                freed.bytes += bytes;
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    removed.push(stem.to_string());
                }
            }
        }

        if !removed.is_empty() {
            let mut cache = self.briefs.lock().unwrap();
            for id in &removed {
                cache.remove(id);
            }
            tracing::info!(
                files = freed.files,
                bytes = freed.bytes,
                "助理：清理了过期抓包"
            );
        }
        freed
    }

    /// 清空全部抓包，返回清掉了多少。
    ///
    /// 只删已落盘的；**进行中的交换不动** —— 它们还在内存里，收尾时照常写进
    /// （新的）文件，正在跑的那一轮不会因为清理而在报文面板里断档。
    pub fn clear(&self) -> CaptureUsage {
        // 全程拿着摘要缓存的锁：`finish` 是「先追加文件、再更新缓存」，锁住缓存
        // 就保证它要么整个排在清理之前（文件被删、缓存被清），要么排在之后
        // （写进新文件、缓存里没有这条会话，下次查询从文件重建）——
        // 不会留下「文件没了、缓存里还有」的幽灵行。
        let mut cache = self.briefs.lock().unwrap();
        let mut freed = CaptureUsage::default();
        for (path, bytes) in self.files() {
            if std::fs::remove_file(&path).is_ok() {
                freed.files += 1;
                freed.bytes += bytes;
            }
        }
        cache.clear();
        freed
    }

    /// 会话被删时一并清掉它的抓包。不删的话这个目录会跟着历史会话一直长 ——
    /// 而且它是所有按会话分文件的目录里最大的那个。
    pub fn remove(&self, session_id: &str) -> bool {
        let mut cache = self.briefs.lock().unwrap();
        cache.remove(session_id);
        std::fs::remove_file(self.path_for(session_id)).is_ok()
    }

    /// 配对键：关联标签 + URL。
    ///
    /// 不用顺序配对：钩子会同时服务并发请求（并行子 agent），「上一条请求」那种
    /// 假设并发一上来就错。放在仓库上是因为多个钩子共用一个 pending 表。
    fn key(req: &HttpRequest) -> String {
        let corr = req
            .correlation
            .as_ref()
            .map(|c| c.to_string())
            .unwrap_or_default();
        format!("{corr}|{}", req.url)
    }

    /// 请求发出时就建档。此刻还不知道响应，但 URL、渠道、模型、请求体全都有 ——
    /// 这些正是排障时最先想看的东西。
    fn begin(&self, req: &HttpRequest, route: &Route, owner: u64) {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let meta: Option<llm_adapt_core::RequestMeta> = req
            .correlation
            .as_ref()
            .and_then(|c| serde_json::from_value(c.clone()).ok());
        let rec = ExchangeRecord {
            id: format!("x{}-{seq}", self.boot),
            ts: crate::protocol::now_ms(),
            seq,
            meta,
            method: format!("{:?}", req.method),
            url: req.url.clone(),
            protocol: route.protocol.clone(),
            channel: route.channel.clone(),
            model: route.model.clone(),
            request_headers: redact(&req.headers),
            request_body: text_of(&req.body),
            status: None,
            response_headers: Vec::new(),
            response_body: String::new(),
            stream_frames: Vec::new(),
            stream_error: None,
            ttfb_ms: None,
            total_ms: None,
        };
        self.pending.lock().unwrap().insert(
            Self::key(req),
            Pending {
                rec,
                started: Instant::now(),
                first_chunk_at: None,
                seq,
                owner,
            },
        );
    }

    fn chunk(&self, req: &HttpRequest, chunk: &Bytes) {
        let mut guard = self.pending.lock().unwrap();
        let Some(p) = guard.get_mut(&Self::key(req)) else {
            return;
        };
        if p.first_chunk_at.is_none() {
            p.first_chunk_at = Some(Instant::now());
            p.rec.ttfb_ms = Some(p.started.elapsed().as_millis());
        }
        // 首块就带上响应状态 —— 状态码在 `execute_stream` 里就拿到了，
        // 但那时没有钩子时机；第一块是能补上的最早时刻。
        p.rec.stream_frames.push(text_of(chunk));
    }

    fn finish(&self, req: &HttpRequest, fill: impl FnOnce(&mut ExchangeRecord)) {
        let Some(mut p) = self.pending.lock().unwrap().remove(&Self::key(req)) else {
            return;
        };
        fill(&mut p.rec);
        p.rec.total_ms = Some(p.started.elapsed().as_millis());
        let sid = p.rec.meta.as_ref().and_then(|m| m.session_id.clone());
        let sid = sid.as_deref().unwrap_or("_orphan");
        self.append(sid, &p.rec);
        // 摘要缓存已在用的话跟着追加；还没查询过就不用管 —— 首次 `briefs()`
        // 会把这份记录一并从文件里读出来。
        if let Ok(mut cache) = self.briefs.lock()
            && let Some(list) = cache.get_mut(sid)
        {
            // 与 `briefs()` 首次建表并发时可能已经包含这一条。
            if !list.iter().any(|b| b.id == p.rec.id) {
                list.push(p.rec.brief());
            }
        }
    }
}

/// 把交换写进 [`CaptureStore`] 的钩子。
///
/// 同一份数据可能被多个钩子共写：主对话一个、切模型/副模型各一个。所以
/// 进行中的交换和序号都放在 [`CaptureStore`] 里，钩子只带自己那条路线的标签。
pub struct CaptureHook {
    store: Arc<CaptureStore>,
    /// 自己建档的交换用它标记 `Pending::owner`，丢弃时据此清理。
    id: u64,
    /// 这条路线（provider）的标签：协议、渠道、模型引用。
    ///
    /// 钩子先建、路线后知道（解析 provider 时才定下来），所以留一个回填口子 ——
    /// 回填发生在任何请求之前，钩子读到的一定是已填好的值。
    route: Mutex<Route>,
}

/// 钩子编号。钩子可能不止一个（主对话、切模型、副模型），编号用来认领 pending。
static NEXT_HOOK_ID: AtomicU64 = AtomicU64::new(0);

impl CaptureHook {
    pub fn new(store: Arc<CaptureStore>) -> Self {
        Self {
            store,
            id: NEXT_HOOK_ID.fetch_add(1, Ordering::Relaxed),
            route: Mutex::new(Route::default()),
        }
    }

    /// 告诉钩子这条路线用的是哪个协议、哪个渠道、哪个模型。每次解析 provider
    /// 之后都要调一次（换模型可能换协议、换渠道）。
    pub fn set_route(
        &self,
        protocol: impl Into<String>,
        channel: impl Into<String>,
        model: impl Into<String>,
    ) {
        *self.route.lock().unwrap() = Route {
            protocol: Some(protocol.into()),
            channel: Some(channel.into()),
            model: Some(model.into()),
        };
    }
}

impl Drop for CaptureHook {
    fn drop(&mut self) {
        // 钩子随 provider 一起丢弃（换模型 / 关会话）。正常情况下没跑完的请求
        // 会先拿到 `on_stream_end`；这里兜的是回调没来的情况 —— 别让幽灵条目
        // 永远留在「进行中」。
        if let Ok(mut pending) = self.store.pending.lock() {
            pending.retain(|_, p| p.owner != self.id);
        }
    }
}

impl RequestHook for CaptureHook {
    fn before_request(&self, req: &HttpRequest) {
        let route = self.route.lock().unwrap().clone();
        self.store.begin(req, &route, self.id);
    }

    fn after_raw_response(&self, req: &HttpRequest, resp: &RawHttpResponse) {
        let body = text_of(&resp.body);
        self.store.finish(req, |rec| {
            rec.status = Some(resp.status);
            rec.response_headers = redact(&resp.headers);
            rec.response_body = body;
        });
    }

    fn on_stream_chunk(&self, req: &HttpRequest, chunk: &Bytes) {
        self.store.chunk(req, chunk);
    }

    fn on_stream_end(&self, req: &HttpRequest) {
        self.store.finish(req, |_| {});
    }
}

/// 密钥不落盘。报文是给人看的，不该顺手把 key 抄一份到磁盘上。
fn redact(headers: &[(String, String)]) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(k, v)| {
            let lower = k.to_ascii_lowercase();
            let sensitive = lower == "authorization"
                || lower == "x-api-key"
                || lower.contains("api-key")
                || lower.contains("token");
            if sensitive {
                (k.clone(), "***".to_string())
            } else {
                (k.clone(), v.clone())
            }
        })
        .collect()
}

fn text_of(bytes: &[u8]) -> String {
    std::str::from_utf8(bytes)
        .map(str::to_string)
        .unwrap_or_else(|_| format!("<{} 字节的二进制>", bytes.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use llm_adapt_core::{HttpMethod, RequestMeta, RequestPurpose};

    fn req(url: &str, sid: Option<&str>) -> HttpRequest {
        HttpRequest {
            method: HttpMethod::Post,
            url: url.to_string(),
            headers: vec![("authorization".into(), "Bearer sk-secret".into())],
            body: br#"{"model":"m"}"#.to_vec(),
            correlation: Some(
                serde_json::to_value(RequestMeta {
                    session_id: sid.map(str::to_string),
                    agent_id: None,
                    turn: 3,
                    round: 1,
                    purpose: RequestPurpose::MainTurn,
                })
                .unwrap(),
            ),
        }
    }

    fn tmp_store() -> (Arc<CaptureStore>, PathBuf) {
        // 并发跑测试时毫秒级时间戳会撞，必须再加个递增序号。
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("carter-app-cap-{}-{n}", crate::protocol::now_ms()));
        (Arc::new(CaptureStore::open(dir.clone())), dir)
    }

    #[test]
    fn non_streaming_exchange_is_persisted_with_correlation() {
        let (store, dir) = tmp_store();
        let hook = CaptureHook::new(store.clone());
        let r = req("https://api.example/v1/messages", Some("sess-1"));
        hook.before_request(&r);
        hook.after_raw_response(
            &r,
            &RawHttpResponse {
                status: 200,
                headers: vec![("content-type".into(), "application/json".into())],
                body: Bytes::from_static(br#"{"ok":true}"#),
            },
        );

        let recs = store.load("sess-1");
        assert_eq!(recs.len(), 1, "落盘路径应按会话分文件");
        let rec = &recs[0];
        assert_eq!(rec.status, Some(200));
        assert_eq!(rec.request_body, r#"{"model":"m"}"#);
        assert_eq!(rec.response_body, r#"{"ok":true}"#);
        let meta = rec.meta.as_ref().unwrap();
        assert_eq!(meta.turn, 3);
        assert_eq!(meta.round, 1);
        // 密钥不落盘。
        assert_eq!(rec.request_headers[0].1, "***");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 流式：分块到达、结束时收尾，且首块时间被记为 ttfb。
    #[test]
    fn streaming_exchange_flushes_on_stream_end() {
        let (store, dir) = tmp_store();
        let hook = CaptureHook::new(store.clone());
        let r = req("https://api.example/v1/responses", Some("sess-2"));
        hook.before_request(&r);
        hook.on_stream_chunk(&r, &Bytes::from_static(b"data: {\"a\":1}\n\n"));
        hook.on_stream_chunk(&r, &Bytes::from_static(b"data: [DONE]\n\n"));
        // 流没结束前不该落盘 —— 落早了后续分块就丢了。
        assert!(store.load("sess-2").is_empty());
        hook.on_stream_end(&r);

        let recs = store.load("sess-2");
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].stream_frames.len(), 2);
        assert!(recs[0].ttfb_ms.is_some());
        assert!(recs[0].total_ms.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 请求一发出就能被列表看见，且带着渠道/模型 —— 不必等响应。
    #[test]
    fn in_flight_exchange_is_visible_before_response() {
        let (store, dir) = tmp_store();
        let hook = CaptureHook::new(store.clone());
        hook.set_route("anthropic", "官方", "官方/claude");
        let r = req("https://api.example/v1/messages", Some("sess-3"));
        hook.before_request(&r);

        let active = store.active_briefs("sess-3");
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].channel.as_deref(), Some("官方"));
        assert_eq!(active[0].model.as_deref(), Some("官方/claude"));
        assert_eq!(active[0].protocol.as_deref(), Some("anthropic"));
        assert!(active[0].total_ms.is_none());
        // 还没收完，不该落盘。
        assert!(store.load("sess-3").is_empty());
        // 进行中的也能按 id 取到（点开详情不能等它结束），请求体此刻就有。
        let rec = store.get("sess-3", &active[0].id).unwrap();
        assert_eq!(rec.request_body, r#"{"model":"m"}"#);

        hook.on_stream_end(&r);
        assert!(store.active_briefs("sess-3").is_empty());
        assert_eq!(store.load("sess-3").len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 摘要缓存先建好之后，后续收尾的记录也要能增量进去（列表每秒查询）。
    #[test]
    fn briefs_pick_up_exchanges_finished_after_the_cache_is_built() {
        let (store, dir) = tmp_store();
        assert!(store.briefs("s1").is_empty());

        let hook = CaptureHook::new(store.clone());
        hook.set_route("openai_chat", "中转", "中转/gpt");
        let r = req("https://api.example/v1/chat/completions", Some("s1"));
        hook.before_request(&r);
        hook.after_raw_response(
            &r,
            &RawHttpResponse {
                status: 200,
                headers: vec![],
                body: Bytes::from_static(br#"{"ok":true}"#),
            },
        );

        let briefs = store.briefs("s1");
        assert_eq!(briefs.len(), 1);
        assert_eq!(briefs[0].channel.as_deref(), Some("中转"));
        assert_eq!(briefs[0].model.as_deref(), Some("中转/gpt"));
        assert_eq!(briefs[0].status, Some(200));
        assert!(briefs[0].total_ms.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 多个钩子共用一个仓库：id 不能各自从 0 数（界面上按 id 选中报文）。
    #[test]
    fn ids_are_unique_across_hooks() {
        let (store, dir) = tmp_store();
        let a = CaptureHook::new(store.clone());
        let b = CaptureHook::new(store.clone());
        let ra = req("https://api.example/a", Some("s1"));
        let rb = req("https://api.example/b", Some("s1"));
        a.before_request(&ra);
        b.before_request(&rb);

        let ids: Vec<_> = store
            .active_briefs("s1")
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 并发请求必须各归各的，不能靠「上一条请求」配对。
    #[test]
    fn concurrent_requests_do_not_cross_pair() {
        let (store, dir) = tmp_store();
        let hook = CaptureHook::new(store.clone());
        let a = req("https://api.example/a", Some("s1"));
        let b = req("https://api.example/b", Some("s1"));
        // 两个请求都先发出去，再陆续收响应（交错的顺序）。
        hook.before_request(&a);
        hook.before_request(&b);
        hook.after_raw_response(
            &b,
            &RawHttpResponse {
                status: 500,
                headers: vec![],
                body: Bytes::from_static(b"B"),
            },
        );
        hook.after_raw_response(
            &a,
            &RawHttpResponse {
                status: 200,
                headers: vec![],
                body: Bytes::from_static(b"A"),
            },
        );

        let recs = store.load("s1");
        let by_url: std::collections::HashMap<_, _> =
            recs.iter().map(|r| (r.url.clone(), r.clone())).collect();
        assert_eq!(by_url["https://api.example/a"].status, Some(200));
        assert_eq!(by_url["https://api.example/b"].status, Some(500));
        assert_eq!(by_url["https://api.example/a"].response_body, "A");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 列表按**发起**顺序排，而不是完成顺序。
    ///
    /// 记录是响应收尾时追加文件的：先发出去的长请求会被后发的短请求挤到后面，
    /// 起标题、记忆建议这类旁路请求也会插进主对话中间 —— 界面上就是「顺序乱了」。
    #[test]
    fn listing_is_ordered_by_start_not_completion() {
        let (store, dir) = tmp_store();
        let hook = CaptureHook::new(store.clone());
        let first = req("https://api.example/long", Some("s1"));
        let second = req("https://api.example/short", Some("s1"));
        hook.before_request(&first);
        hook.before_request(&second);
        // 后发的先收尾。
        hook.after_raw_response(
            &second,
            &RawHttpResponse {
                status: 200,
                headers: vec![],
                body: Bytes::from_static(b"B"),
            },
        );
        hook.after_raw_response(
            &first,
            &RawHttpResponse {
                status: 200,
                headers: vec![],
                body: Bytes::from_static(b"A"),
            },
        );

        let urls: Vec<String> = store
            .listing("s1")
            .into_iter()
            .map(|(b, _)| b.url)
            .collect();
        assert_eq!(
            urls,
            ["https://api.example/long", "https://api.example/short"]
        );

        // 进行中的也按发起位置插入，不钉在末尾。
        let third = req("https://api.example/running", Some("s1"));
        hook.before_request(&third);
        let rows = store.listing("s1");
        assert_eq!(rows.len(), 3);
        assert!(rows[2].1, "进行中的应标成 in_flight");
        assert_eq!(rows[2].0.url, "https://api.example/running");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// id 要跨进程重启唯一：抓包文件是按会话累积的，`seq` 每次从 0 数就会撞车。
    #[test]
    fn ids_stay_unique_when_the_store_reopens() {
        let (_, dir) = tmp_store();
        let r = req("https://api.example/a", Some("s1"));

        let mut ids = Vec::new();
        for _ in 0..2 {
            // 模拟应用重启：同一个目录、新的仓库、序号从 0 重新数。
            let store = Arc::new(CaptureStore::open(dir.clone()));
            let hook = CaptureHook::new(store.clone());
            hook.before_request(&r);
            hook.on_stream_end(&r);
            ids.push(store.load("s1").last().unwrap().id.clone());
        }
        assert_ne!(ids[0], ids[1], "重启后新写的记录不能用上次的 id");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 老版本留下的重复 id（同一个文件里两次 `x0`）读取时要归一：后出现的补后缀，
    /// 且 `get` 按后缀只能取到那一条。
    #[test]
    fn duplicated_ids_in_old_files_are_disambiguated_on_load() {
        let (store, dir) = tmp_store();
        let mut rec = ExchangeRecord {
            id: "x0".into(),
            ts: crate::protocol::now_ms(),
            seq: 0,
            meta: None,
            method: "POST".into(),
            url: "https://api.example/a".into(),
            protocol: None,
            channel: None,
            model: None,
            request_headers: Vec::new(),
            request_body: "first".into(),
            status: Some(200),
            response_headers: Vec::new(),
            response_body: String::new(),
            stream_frames: Vec::new(),
            stream_error: None,
            ttfb_ms: None,
            total_ms: Some(1),
        };
        store.append("s1", &rec);
        rec.ts += 1;
        rec.request_body = "second".into();
        store.append("s1", &rec);

        let recs = store.load("s1");
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].id, "x0");
        assert_eq!(recs[1].id, "x0#2", "后出现的重复 id 要补后缀");
        assert_eq!(store.get("s1", "x0").unwrap().request_body, "first");
        assert_eq!(store.get("s1", "x0#2").unwrap().request_body, "second");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn finish_one(hook: &CaptureHook, url: &str, sid: &str) {
        let r = req(url, Some(sid));
        hook.before_request(&r);
        hook.after_raw_response(
            &r,
            &RawHttpResponse {
                status: 200,
                headers: vec![],
                body: Bytes::from_static(b"ok"),
            },
        );
    }

    /// 一键清理：文件与摘要缓存一起清，回执里是清掉的量；进行中的不受影响。
    #[test]
    fn clear_removes_files_and_cache_but_keeps_in_flight() {
        let (store, dir) = tmp_store();
        let hook = CaptureHook::new(store.clone());
        finish_one(&hook, "https://api.example/a", "s1");
        finish_one(&hook, "https://api.example/b", "s2");
        // 先把摘要缓存建起来 —— 清理后它不能还留着旧行。
        assert_eq!(store.briefs("s1").len(), 1);
        // 目录里别人的文件不归我们管。
        std::fs::write(dir.join("note.txt"), "keep").unwrap();

        let running = req("https://api.example/running", Some("s1"));
        hook.before_request(&running);

        let before = store.usage();
        assert_eq!(before.files, 2);
        assert!(before.bytes > 0);

        let freed = store.clear();
        assert_eq!(freed, before, "回执应等于清理前的占用");
        assert_eq!(store.usage(), CaptureUsage::default());
        assert!(store.briefs("s1").is_empty(), "缓存里不能留幽灵行");
        assert!(dir.join("note.txt").exists());

        // 清理时还在跑的那条：仍然看得见，收尾后照常落盘。
        assert_eq!(store.active_briefs("s1").len(), 1);
        hook.on_stream_end(&running);
        let urls: Vec<_> = store.briefs("s1").into_iter().map(|b| b.url).collect();
        assert_eq!(urls, ["https://api.example/running"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 删会话只带走它自己的抓包。
    #[test]
    fn remove_drops_only_that_session() {
        let (store, dir) = tmp_store();
        let hook = CaptureHook::new(store.clone());
        finish_one(&hook, "https://api.example/a", "s1");
        finish_one(&hook, "https://api.example/b", "s2");
        assert_eq!(store.briefs("s1").len(), 1);

        assert!(store.remove("s1"));
        assert!(store.briefs("s1").is_empty());
        assert_eq!(store.load("s2").len(), 1);
        // 本来就没有：不算错，只是没删到东西。
        assert!(!store.remove("never"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn session_id_with_path_separators_cannot_escape_the_root() {
        let (store, dir) = tmp_store();
        let hook = CaptureHook::new(store.clone());
        let r = req("https://api.example/x", Some("../../evil"));
        hook.before_request(&r);
        hook.after_raw_response(
            &r,
            &RawHttpResponse {
                status: 200,
                headers: vec![],
                body: Bytes::new(),
            },
        );
        // 文件名被清洗过，仍然落在这个目录里。
        let written: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(written.len(), 1);
        assert!(!written[0].file_name().to_string_lossy().contains(".."));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn prune_drops_old_files_and_enforces_the_total_cap() {
        let (store, dir) = tmp_store();
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, bytes: usize| {
            let path = dir.join(format!("{name}.jsonl"));
            std::fs::write(&path, vec![b'x'; bytes]).unwrap();
            path
        };
        let old = write("old", 10);
        write("newer", 10);

        // 把「当前时间」往后挪 30 天：两份文件都成了 30 天前的。
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(30 * 86_400);

        // 按时间：超过 14 天的全被删。
        let freed = store.prune_at(14, u64::MAX, later);
        assert_eq!(freed.files, 2);
        assert_eq!(freed.bytes, 20);
        assert!(!old.exists());
        assert!(!dir.join("newer.jsonl").exists());

        // 时间不超限、总量超限：只按总量删。
        write("a", 10);
        write("b", 10);
        let freed = store.prune_at(14, 10, std::time::SystemTime::now());
        assert_eq!(freed.files, 1);
        assert_eq!(store.usage().bytes, 10);

        // 目录不存在时也不该炸。
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(store.prune_at(14, 0, later), CaptureUsage::default());
    }
}
