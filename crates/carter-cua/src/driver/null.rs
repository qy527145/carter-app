//! 什么都不会的驱动。
//!
//! 存在的意义不是"占位"：它让 `carter-cua` 在 macOS / Linux / Android / iOS
//! 上**照样编得过、测试跑得过**，并且把「缺什么」写进 `Capabilities::keystroke_notation`
//! 里 —— 模型和用户看到的是一句能照着做的话，而不是一句 `unimplemented`。

use async_trait::async_trait;
use serde_json::Value;

use crate::driver::CuaDriver;
use crate::types::{Capabilities, CuaError, CuaResult, Platform};

pub struct NullDriver {
    caps: Capabilities,
}

impl NullDriver {
    pub fn new(platform: Platform, reason: &str) -> Self {
        Self {
            caps: Capabilities::unsupported(platform, reason),
        }
    }

    pub fn for_current_platform() -> Self {
        let platform = Platform::current();
        let reason = match platform {
            Platform::Macos => "macOS 驱动只在 macOS 上编译（当前构件的目标平台不是 macOS）",
            Platform::Linux => {
                "Linux 驱动尚未实现：X11 下可走 AT-SPI2（D-Bus），Wayland 没有通用方案"
            }
            Platform::Android => {
                "Android 没有跨应用桌面自动化：只能由应用内 AccessibilityService 操作，且需用户在系统设置里手动开启"
            }
            Platform::Ios => "iOS 没有公开的跨应用自动化能力",
            _ => "当前平台没有 computer use 驱动",
        };
        Self::new(platform, reason)
    }
}

#[async_trait]
impl CuaDriver for NullDriver {
    fn capabilities(&self) -> Capabilities {
        self.caps.clone()
    }

    async fn dispatch(&self, action: &str, _args: Value) -> CuaResult<Value> {
        Err(CuaError::unsupported(format!(
            "{action}: {}",
            self.caps.keystroke_notation
        )))
    }
}
