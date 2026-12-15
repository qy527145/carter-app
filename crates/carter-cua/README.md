# carter-cua

computer use 的**契约层**。移植自 DeepSeek Harness 的 `@deepseek-ai/dsh-cua`
（`packages/computer-use/cua`），用 Rust 重写，不依赖 Tauri，可被 carter-app /
carter CLI / 其它应用共用。

## 它是什么，不是什么

✅ **是**：动作分发表、应用级授权、元素快照代际、坐标空间换算、截图准入、
按键保持与释放、单槽位驱动注册表。

❌ **不是**：跨平台的桌面操作实现。驱动是「一平台一个」，见下表。

DSH 自己的选择也是如此 —— 文档里明写 `no common desktop-operation methods or
model-controlled selector`：provider 自带动作目录，注册表只记名字。

## 分层

```
工具层（carter 的 Tool）        ← 不在这里
     │
[Cua] 四道关卡（policy.rs）     ← 授权 → 代际 → 分发 → 截图准入
     │
[CuaDriver] 平台驱动
     │
系统 API
```

## 驱动现状

| 平台 | 状态 | 说明 |
| --- | --- | --- |
| Windows 11 x64 | 可用 | 窗口枚举、截图、点击/拖动/滚动、打字、按键、前台切换 |
| macOS 14+ | 未实现 | 需要 AXUIElement + CGEvent + ScreenCaptureKit + 两项系统权限 |
| Linux | 未实现 | X11 可走 AT-SPI2；Wayland 无通用方案 |
| Android | 不可用 | 只能应用内 AccessibilityService，且需用户手动开启 |
| iOS | 不可用 | 没有公开的跨应用自动化能力 |

未实现的平台由 [`NullDriver`] 顶上：照样编得过、测得过，`Capabilities` 里带着
一句能照着做的原因，模型看到的不是 `unimplemented`。

## Windows 驱动还没做的

`get_tree` / `invoke` / `set_value`（UI Automation）。口子已经留好，见
`src/driver/windows.rs` 末尾的注释；写好后把这三个名字加进 `METHODS`、
`app_level_accessibility` 置 `true`，上层一行不用改。

**这一步是关键**：现在这一版只能靠截图 + 坐标，模型看不见控件语义，长任务会反复
试错。UIA 补上之后才能走「读树 → invoke」那条不碰鼠标的路。

## 三个反直觉的约定

1. **元素 id 只对最新快照有效。** `get_tree` 一次，上一代的 id 全部作废，
   拿旧 id 操作返回 `ELEMENT_STALE`。id 形如 `<generation>:<index>`，代际由
   契约层贴，驱动只返回序号。
2. **默认拒绝。** 没有授权记录的应用一律 `APP_ACCESS_DENIED`，拒绝发生在驱动
   之前 —— 驱动一次都不会被调到。
3. **截图准入。** 当前模型路由收不到图时，`screenshot` 直接报
   `MODEL_DOES_NOT_SUPPORT_IMAGES`，而不是把图丢掉让模型对着一句
   `[image content omitted]` 猜。

## 用法

```rust
use std::sync::Arc;
use carter_cua::{Admission, Cua, Grant, GrantStore, driver};

let driver = driver::platform_driver();          // Windows 上是 WindowsDriver
let grants = GrantStore::open("~/.carter-app/cua-grants.json");
let cua = Cua::new(driver, grants, Admission::image_capable());

cua.grant("1234567", Grant::Allow)?;             // 窗口句柄就是应用 id
let apps = cua.run("list_apps", serde_json::json!({})).await?;
let tree = cua.run("get_tree", serde_json::json!({ "app": "1234567" })).await?;
```

出错或中断后务必调 `cua.release_inputs().await` —— 一次没松开的 Ctrl 会让用户
接下来所有操作都变形。

## 测试

```bash
cargo test -p carter-cua      # 25 个，全部不碰系统 API
cargo clippy -p carter-cua --all-targets -- -D warnings
```

`tests/policy.rs` 用假驱动验四道关卡的顺序与改写规则 —— 真机上的点击没法在 CI
里断言，但"什么情况下根本不该点"可以。
