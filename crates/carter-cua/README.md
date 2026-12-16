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
| Windows 11 x64 | 可用 | 窗口枚举、UIA 读树 / invoke / set_value、截图、点击/拖动/滚动、打字、按键、前台切换 |
| macOS 14+ | 可用 | AXUIElement 读树 / invoke / set_value、CGEvent 点击/拖动/滚动/打字/按键、ScreenCaptureKit 截图；需要「辅助功能」与「屏幕录制」两项权限 |
| Linux | 未实现 | X11 可走 AT-SPI2；Wayland 无通用方案 |
| Android | 不可用 | 只能应用内 AccessibilityService，且需用户手动开启 |
| iOS | 不可用 | 没有公开的跨应用自动化能力 |

未实现的平台由 [`NullDriver`] 顶上：照样编得过、测得过，`Capabilities` 里带着
一句能照着做的原因，模型看到的不是 `unimplemented`。

### 平台权限

macOS 把「操作别的程序」拆成了两项 TCC 权限，和本 crate 的应用级授权是两件事：

| 权限 | 用到它的动作 | 没开时的表现 |
| --- | --- | --- |
| 辅助功能 `accessibility` | `get_tree` / `invoke` / `set_value`，以及所有指针键盘动作 | `PERMISSION_DENIED`，首次用时弹一次系统对话框；设置页有「去授权」 |
| 屏幕录制 `screen_recording` | `screenshot` | `PERMISSION_DENIED`；授权后通常要重启应用 |

两项都通过 `CuaDriver::permissions()` / `request_permission(kind)` 暴露，设置页
据此显示状态并提供一键跳转。Window / app 列表不需要这两项权限（窗口标题除外）。

## 已知限制

* **树的深度取决于应用暴露多少。** UIA / AX 都是应用自己实现的：命令提示符能读到
  `title_bar` / `tab` / `menu_bar` / 窗口按钮，而 VS Code（Electron）只暴露到
  外层几个 pane，编辑器区域读不出来。这类应用只能退到「截图 + 坐标」。
* **`invoke` 需要元素支持 Invoke 模式 / `AXPress`。** 自定义控件常常只支持坐标
  点击，这时返回的是 `NATIVE_ERROR` 而不是静默失败。
* **所有指针与键盘操作都是 L1（系统输入）。** 两边的驱动都会真的接管鼠标键盘：
  Windows 走 `SendInput`，macOS 走 `CGEvent`。`background_input` 能力声明为
  `false`，界面该据此提示用户。
* **macOS 的键盘输入只投给前台应用。** `type_text` / `press_key` 走系统事件流；
  目标不在前台时驱动直接返回 `WINDOW_CHANGED`，避免文字漏进用户正在写的窗口。
* **macOS 的截图坐标要除以 `scale`。** 坐标单位是点，Retina 屏上一张图可能是
  2 倍像素；`screenshot` 的返回值里带 `scale`（图像像素 / 窗口点）。被
  `MAX_SCREENSHOT_EDGE` 压过之后 `scale` 会相应变小。

## 遍历参数为什么由驱动自己记

`get_tree` 可以带 `max_elements` / `max_depth`，它们会改变元素序号。`invoke`
只收到一个序号，所以驱动必须按**同一组**参数重走一遍遍历，否则序号会指到
别的控件上。这条约束在契约层看不到 —— 契约层的「代际」只保证「树没换过」，
不保证「遍历参数没变」。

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
cargo run -p carter-cua --example smoke   # 真机只读冒烟：列窗口、读树、截图
cargo clippy -p carter-cua --all-targets -- -D warnings
```

`tests/policy.rs` 用假驱动验四道关卡的顺序与改写规则 —— 真机上的点击没法在 CI
里断言，但"什么情况下根本不该点"可以。
