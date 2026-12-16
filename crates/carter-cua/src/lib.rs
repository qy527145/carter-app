//! 跨平台 computer use 的契约层。
//!
//! 移植自 DeepSeek Harness 的 `@deepseek-ai/dsh-cua`（见
//! `packages/computer-use/cua/README.md`）。刻意保留它三个反直觉的设计，
//! 因为它们都是踩出来的：
//!
//! 1. **没有统一的桌面操作方法表。** 驱动自带动作目录（[`CuaDriver::actions`]），
//!    上层只按名字分发。DSH 的原话是 `no common desktop-operation methods or
//!    model-controlled selector` —— 硬抽象一套跨平台的 `click/type` 会立刻被
//!    平台的差异撕碎（Windows 的 UIA 与 macOS 的 AX 在"窗口"这个概念上都不一致）。
//! 2. **元素 id 只对最新一次快照有效。** 读一次树就让上一代的 id 全部失效，
//!    操作永远用最新的。见 [`snapshot`]。
//! 3. **干扰等级阶梯。** 能用后台就不动焦点，非要动才申请系统输入。见
//!    [`types::Disruption`]。
//!
//! ## 分层
//!
//! ```text
//!   工具层（carter 的 Tool）        ← 不在这里：要把 carter::tools::Tool 依赖进来
//!        │
//!   [Cua] 门面（policy.rs）         ← 权限、快照代际、坐标映射、截图准入、按键保持
//!        │
//!   [CuaDriver] 平台驱动            ← windows.rs / macos.rs / null.rs
//!        │
//!   系统 API（UIA / AX / SendInput）
//! ```
//!
//! 只有最底下那层是平台相关的。上面三层在 Windows / macOS / Linux / Android /
//! iOS 上是同一份代码 —— 这就是「多端复用」在这里的确切含义。

pub mod compact;
pub mod consent;
pub mod driver;
pub mod geometry;
pub mod policy;
pub mod snapshot;
pub mod types;

pub use consent::{Grant, GrantStore};
pub use driver::{CuaDriver, Registry};
pub use policy::{Admission, ConsentGate, Cua};
pub use types::{
    ActionSpec, Capabilities, CuaError, Disruption, ErrorCode, PermissionState, Point, Rect,
    action_schema,
};

/// 本 crate 支持的最大截图边长。与 carter 的图片管线一致（长边 1568px 降采样），
/// 这里再挡一道，免得驱动返回一张 8K 原图把多模态 token 打爆。
pub const MAX_SCREENSHOT_EDGE: u32 = 1568;
