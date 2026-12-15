//! 运行平台与 shell 探测 —— 复用 carter 的那一份，本模块只多一个 GUI 专属的
//! [`ensure_user_paths`]。
//!
//! ## 为什么这里几乎是空的
//!
//! shell 探测、`CREATE_NO_WINDOW`、bash 工具描述都是「基础能力」，carter 里已经有一份
//! 完整的（CLI 自己也要用）。早先 app 抄了一份，两份逐行相同 —— 改一边忘一边就会
//! 出现「CLI 能跑、app 却 spawn 不到 shell」这种只在某个平台复现的问题。
//!
//! 现在统一指向 `carter::platform`，`bash_tool_description` 也就自动带上了 carter
//! 每一轮对描述的更新（`bash` 的 `run_in_background`、`cd` 保留、看图指引等）。
//!
//! ## 只有 `ensure_user_paths` 留在 app
//!
//! 它服务的是**GUI 进程**的处境：从 Finder / 开始菜单启动时不读 shell 启动文件，
//! PATH 里没有 `/usr/local/bin`、`~/.local/bin`，「我终端里明明能跑 `dws`」在应用里
//! 就是不认。CLI 从终端启动，天然没有这个问题，所以这个函数只属于宿主侧。

pub use carter::platform::{
    Os, Shell, ShellKind, bash_tool_description, bash_tool_description_leaked, current_os,
    detect_shell, os_label, which,
};

// `hide_console` 系列只在 Windows 上存在（那里才有 `CREATE_NO_WINDOW`）。调用点
// 本来就都包在 `#[cfg(windows)]` 里，这里跟着门一次，非 Windows 上不必凭空造一个
// 空函数 —— 那会让「忘了加 cfg」的调用点静默通过。
#[cfg(windows)]
pub use carter::platform::{CREATE_NO_WINDOW, hide_console, hide_console_async};

use std::path::PathBuf;

/// 起子进程的唯一入口（阻塞版）。
///
/// ## 为什么要有这个函数，而不是每个点自己带 flag
///
/// 装好的包里本进程是 GUI 子系统、**没有控制台可以继承**，于是每起一个控制台程序，
/// 系统都会给它开一个新的控制台窗口。`CREATE_NO_WINDOW` 能压住它，但它得**每一个**
/// `Command::new` 都记得写一次 —— 而实际上漏得比记得多。用户看到的不是「某个功能
/// 坏了」，是「点一下闪一下黑框」：
///
/// * 档案初始化当场起 `bun` / `node` / `rustc` / `python3` / `git` 五次，前四个必然
///   在，一次点下去就是连着几个黑窗口；
/// * 连接器的安装、登录、账号增删各有自己的一次 `Command::new`，每处都漏过一遍。
///
/// 所以「隐藏控制台」不放在调用点，放在构造函数里：调用点写
/// `platform::command("git")`，忘不掉。非 Windows 上这就是一层零成本的包装。
///
/// 规矩由 `tests::no_one_spawns_without_going_through_platform` 守着 —— 它扫源码，
/// 出现任何裸的 `process::Command::new` 都会失败。
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    hide_console(&mut cmd);
    cmd
}

/// [`command`] 的 tokio 版。异步起进程的地方（连接器、观察源、bash 之外的长跑命令）
/// 都走它。
pub fn tokio_command(program: impl AsRef<std::ffi::OsStr>) -> tokio::process::Command {
    #[allow(unused_mut)]
    let mut cmd = tokio::process::Command::new(program);
    #[cfg(windows)]
    hide_console_async(&mut cmd);
    cmd
}

/// 把用户登录 shell 里的 `PATH` 合进本进程的 `PATH`。
///
/// ## 为什么需要
///
/// 从 Finder / 开始菜单启动的 GUI 进程**不读 shell 启动文件**，拿到的 PATH 是系统
/// 给的默认值。而用户实际装的东西几乎都靠启动文件补路径：`~/.bun/bin` 写在 `.zshrc`、
/// `~/.cargo/bin` 在 `.zshenv`、`/opt/homebrew/bin` 由安装器写进 `.zprofile`。于是
/// 「我在终端里明明能跑 `bun run dev` / `cargo test` / `dws`，应用的工具里却 command
/// not found」—— 两边差别在 PATH 上，而 PATH 在界面上完全看不见，用户只能困惑。
///
/// ## 怎么补
///
/// 起一次用户自己的登录 + 交互 shell，把它的 `PATH` 读回来放在**前面**（和终端里的
/// 优先级一致）；再补上安装脚本的用户级目录（`~/.local/bin`）兜底 —— 探测失败时
/// （rc 里有交互式的东西、超时、没有 `$SHELL`）这一步仍然管用。探测只做一次并缓存，
/// 代价只在首次启动。
///
/// ## 探测本身在 carter 里
///
/// 起 shell、解析标记行、3 秒超时、缓存都是「基础能力」，实现在
/// `carter::platform::login_shell_path`；合并用 `carter::platform::merge_path`。
/// 本函数只负责宿主自己的那部分：把结果放进进程环境，并补上兜底目录。
///
/// 幂等 —— 装完 CLI 之后再调一次，把新出现的目录补上。
pub fn ensure_user_paths() {
    let mut dirs = carter::platform::login_shell_path().unwrap_or_default();
    if let Some(home) = crate::paths::home_dir() {
        dirs.push(home.join(".local").join("bin"));
    }
    if cfg!(windows) {
        // npm / bun 的全局 bin 在 Windows 上也常常不在这份 PATH 里。
        if let Some(appdata) = std::env::var_os("APPDATA") {
            dirs.push(PathBuf::from(appdata).join("npm"));
        }
    }
    // 不存在的目录不塞进去：登录 shell 的 PATH 里常留着已经卸载的旧工具链。
    dirs.retain(|d| d.is_dir());

    let current: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    let merged = carter::platform::merge_path(&dirs, &current);
    if merged == current {
        return;
    }
    if let Ok(joined) = std::env::join_paths(&merged) {
        // SAFETY（语义上）：`set_var` 在多线程下与并发读 PATH 有数据竞争。
        // 这里只在启动早期、或用户点了「安装」之后的命令层调用，那时没有
        // 别的线程在读 PATH 做决策；而且这是整个应用唯一写 PATH 的地方。
        unsafe { std::env::set_var("PATH", joined) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 复用来的那几项要真的能用 —— 这条挡的是「再导出写漏了某个名字」
    /// 之外更隐蔽的一种：`carter::platform` 里探测到的 shell 在本机 spawn 不起来。
    #[test]
    fn the_detected_shell_is_actually_spawnable() {
        let s = detect_shell();
        let ok = if s.program.is_absolute() {
            // 绝对路径必须真的在。
            s.program.is_file()
        } else {
            // 裸名字必须能从 PATH 解析出来。
            which(&s.program.to_string_lossy()).is_some()
        };
        assert!(
            ok,
            "探测到的 shell `{}` 不存在，spawn 时会报 program not found",
            s.program.display()
        );
    }

    /// 描述必须点出当前是哪一个 shell。这是 shell 探测存在的理由：
    /// 模型看不到我们的进程环境，只能从描述里知道该写 `ls` 还是 `dir`。
    #[test]
    fn the_description_names_the_platform_and_the_shell() {
        let d = bash_tool_description();
        assert!(d.contains(os_label()), "描述里要写明是哪个系统：{d}");
        assert!(
            d.contains("echo $VAR") || d.contains("%VAR%"),
            "描述里要写清环境变量的写法：{d}"
        );
        assert!(
            d.contains("cmd 的内建命令不可用") || d.contains("不是 bash"),
            "描述里要写清哪些命令不存在：{d}"
        );
    }

    /// 补两遍必须和补一遍一样 —— 启动时调一次、装完连接器又调一次，重复项会让
    /// PATH 越滚越长，还会盖住「用户自己改了 PATH」的效果。
    #[test]
    fn ensure_user_paths_is_idempotent() {
        let _guard = crate::paths::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ensure_user_paths();
        let once = std::env::var_os("PATH").unwrap();
        ensure_user_paths();
        let twice = std::env::var_os("PATH").unwrap();
        assert_eq!(once, twice);
        // 兜底目录一定在，不管登录 shell 探测成功没有。
        let dirs: Vec<PathBuf> = std::env::split_paths(&twice).collect();
        if let Some(home) = crate::paths::home_dir() {
            let local = home.join(".local").join("bin");
            if local.is_dir() {
                assert!(dirs.contains(&local), "缺了兜底目录：{dirs:?}");
            }
        }
    }

    /// app 复用的必须就是 carter 那一份，而不是又抄了一遍 —— 两份漂开正是
    /// 这个模块当初要解决的问题。
    #[test]
    fn the_description_is_the_one_carter_ships() {
        assert_eq!(
            bash_tool_description(),
            carter::platform::bash_tool_description()
        );
    }

    /// 起子进程必须过 [`super::command`] / [`super::tokio_command`]，不许裸写
    /// `process::Command::new`。
    ///
    /// 这条扫源码而不是跑进程：`CREATE_NO_WINDOW` 漏掉时进程照跑、功能正常，
    /// 唯一的症状是装好的包里闪一个黑框 —— 测试里看不见，用户却每次都被闪。
    /// 所以把「不许忘」变成编译之外的一道机械检查：新增调用点忘了走入口，这里就红。
    #[test]
    fn no_one_spawns_without_going_through_platform() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut bad: Vec<String> = Vec::new();
        let mut files = 0usize;
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("读得到源码目录") {
                let path = entry.expect("目录项").path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                if path.file_name().and_then(|e| e.to_str()) == Some("platform.rs") {
                    continue; // 入口本身就在这个文件里。
                }
                files += 1;
                let text = std::fs::read_to_string(&path).expect("读得到源码文件");
                for (i, line) in text.lines().enumerate() {
                    let code = line.trim_start();
                    if code.starts_with("//") {
                        continue; // 文档里提到它是正常的。
                    }
                    if line.contains("Command::new(") {
                        let name = path.file_name().unwrap().to_string_lossy().to_string();
                        bad.push(format!("{name}:{}", i + 1));
                    }
                }
            }
        }
        // 扫到了文件才算扫过 —— 目录写错时这条会以「零处违规」假通过。
        assert!(files > 20, "只扫到 {files} 个源文件，路径大概不对");
        assert!(
            bad.is_empty(),
            "这些地方裸起了子进程，Windows 上会闪黑框，改走 platform::command / platform::tokio_command：{bad:#?}"
        );
    }
}
