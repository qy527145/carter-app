//! carter-app 的应用核心。
//!
//! 刻意**不依赖 Tauri**：会话编排、事件桥、状态根都是纯 tokio + carter 的东西，
//! 能在没有 webview 的情况下测。`src-tauri` 只是薄薄一层命令与事件转发。
//!
//! * [`protocol`] —— App ↔ 前端 的 IPC 契约（改这里就要同步改 `src/lib/api.ts`）。
//! * [`shell`] —— 状态根：全部会话 + 事件总线 + 配置快照。
//! * [`session`] —— 会话运行器：一个会话一个 tokio 任务。
//! * [`view`] —— 会话历史 → 前端展示形态（不背 base64 字节）。
//! * [`history`] —— 历史自愈（补断电口）与「回退到某一轮」（重试 / 编辑 / 分叉）。
//! * [`config_edit`] —— 界面里改 `~/.carter/config.toml`（保真写回）。
//! * [`app_settings`] —— 应用私有的界面设置（主题、工具开关）。
//! * [`sessions`] —— 对话管理：重命名 / fork / 删除 / 搜索 / 导出。
//! * [`prompts`] —— 用户打的原文（展开之前）按轮存档，供「编辑」回填。
//! * [`tools`] —— 在 carter 的装配结果之上套一层工具开关。
//! * [`skills`] —— 技能：列举 / 查看 / 启停 / 新建 / 删除。
//! * [`catalog`] —— 全部模型引用摊平成一张带元数据的表；models.dev 缓存的读取 / 刷新。
//! * [`models_sync`] —— 渠道用了目录里没有的模型时，只补那几家服务商的条目。
//! * [`model_probe`] —— 模型连通性测试：发一条最小对话请求，看这条渠道此刻能不能用。
//! * [`templates`] —— 渠道模板（官方服务商的 kind / base_url / 目录 id）。
//! * [`upstream_models`] —— 从上游 `/v1/models` 拉模型清单并对到目录元数据上。
//! * [`input`] —— 输入框里的斜杠命令与 `@文件` 引用。
//! * [`images`] —— 粘贴进来的图片（复用 carter 的内容寻址图片库）。
//! * [`inspect`] —— 抓到的报文解回 IR，供报文面板按语义渲染。
//! * [`markup`] —— 消息里的卡片 / 引文标记：当材料用之前先剥掉。
//! * [`title`] —— 首轮之后用副模型起会话标题（含「别思考」的那层包装）。
//! * [`memory_suggest`] —— 轮末从用户的话里提炼候选记忆，交给用户确认后写入。
//! * [`diary`] —— 个人日记：按天采集、事后整理；记忆与画像的原料。
//! * [`memory`] —— 个人档案：日记整理成画像 / 偏好 / 纠正 / 手头的事，按面注入。
//! * [`steer`] —— 插话：一轮进行中用户补的话，在下一次请求里就带给模型。
//! * [`peers`] —— 跨会话消息：一条会话里的模型给另一条发信、看它说到哪了。
//! * [`platform`] —— 操作系统与 shell 探测（bash 工具的跨平台基础）。
//! * [`net`] —— GitHub 加速站、多源下载、子进程的代理 / 加速环境变量。
//! * [`proxy`] —— 代理：应用默认 → 渠道 / 各外部接口，合成一次请求实际走的路线。
//! * [`assistant`] —— 常驻助理：盯观察源、按规则接单、在后台会话里做完（移植自 dsh-superagent）。

pub mod app_settings;
pub mod assistant;
pub mod capture;
pub mod catalog;
pub mod changes;
pub mod config_edit;
pub mod connectors;
pub mod cua;
pub mod diary;
pub mod history;
pub mod images;
pub mod input;
pub mod inspect;
pub mod markup;
pub mod memory;
pub mod memory_suggest;
pub mod model_probe;
pub mod models_sync;
pub mod net;
pub mod ocr;
pub mod paths;
pub mod peers;
pub mod platform;
pub mod preview;
pub mod prompts;
pub mod protocol;
pub mod proxy;
pub mod scene_models;
pub mod schedules;
pub mod screenshot;
pub mod session;
pub mod sessions;
pub mod shell;
pub mod side;
pub mod skills;
pub mod steer;
pub mod structured;
pub mod stt;
pub mod team;
pub mod templates;
pub mod timeline;
pub mod title;
pub mod tools;
pub mod transcript;
pub mod tts;
pub mod update;
pub mod upstream_models;
pub mod usage;
pub mod view;

pub use app_settings::AppSettings;
pub use capture::{CaptureHook, CaptureStore, CaptureUsage, ExchangeBrief, ExchangeRecord};
/// 长任务目标的数据类型就是 carter 的那份（状态机、持久化、决策都在 carter）。
pub use carter::goal::{self, Goal, GoalStatus};
pub use catalog::{CatalogEntry, CatalogHit, MetaMatch, ModelRow};
pub use changes::{FileDiff, RevertOutcome, TurnFiles};
pub use config_edit::{McpDraft, ModelDraft, ProviderDetail, ProviderDraft};
pub use connectors::{AuthState, CliState, ConnectorRow, SkillState};
pub use input::{CommandRow, FileKind};
pub use model_probe::ModelProbe;
pub use preview::FilePreview;
pub use protocol::{AppEvent, Command, GoalView, SessionEvent, TodoView, ToolUsageView, UsageView};
pub use schedules::{Schedule, ScheduleKind, ScheduleStore};
pub use session::{SessionOptions, StartedSession, start_session};
pub use sessions::{SearchFilter, SearchHit, SessionRow};
pub use shell::{AppShell, SessionHandle};
pub use side::{StartedSide, start_side_session};
pub use skills::SkillRow;
pub use team::{InitOutcome, Store, TeamMeta};
pub use update::ReleaseInfo;
pub use view::{BlockView, MessageView};

/// 该渠道声明不出去的服务端工具（协议没有对应物，或名字不认识）。
///
/// 放在核心而不是外壳里：外壳不该直接认识协议枚举。渠道列表要用它把
/// 「这个渠道的 web_search 不生效」显式标出来 —— 静默忽略会让用户以为开了。
pub fn unsupported_server_tools(cfg: &carter::config::ProviderConfig) -> Vec<String> {
    let pid = cfg.protocol();
    match pid.protocol() {
        Some(proto) => {
            llm_adapt_core::resolve_specs(proto, &cfg.server_tools, cfg.server_tool_max_uses).1
        }
        None => cfg.server_tools.clone(),
    }
}

/// 某个协议能吃下哪些服务端工具。
///
/// 编辑弹窗在用户勾选时就要把「这几个在当前协议下不生效」标出来，而不是等他保存
/// 完再看渠道列表。让前端自己维护一张协议 → 工具名的表是很诱人的，但那张表会和
/// 底座的实现悄悄漂移；这里直接问底座，答案永远是真的。
///
/// 返回 `(生效的, 不生效的)`。
pub fn check_server_tools(kind: &str, tools: &[String]) -> (Vec<String>, Vec<String>) {
    // 只需要 `kind` 与 `server_tools` 两个字段 —— 其余给空值，`protocol()` 只看 kind。
    let cfg = carter::config::ProviderConfig {
        kind: kind.to_string(),
        api_key: None,
        base_url: None,
        models: Default::default(),
        server_tools: tools.to_vec(),
        ..Default::default()
    };
    let unsupported = unsupported_server_tools(&cfg);
    let ok = tools
        .iter()
        .filter(|t| !unsupported.contains(t))
        .cloned()
        .collect();
    (ok, unsupported)
}
