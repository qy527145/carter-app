// 复制到剪贴板。
//
// 只走浏览器 API，不引 Tauri 的 clipboard 插件：这里唯一的用途是「复制一段文字」，
// 而 `navigator.clipboard` 在 WKWebView 的两种构建（dev 的 http://localhost 与
// 打包后的 tauri://localhost）里都算安全上下文。仍保留 execCommand 兜底：
// 某些 WebView 版本在窗口失焦后会拒绝 clipboard API，而菜单项点击本身是用户手势。
//
// 返回 `boolean` 而不是抛异常：调用方要用它决定「按钮就地变成对勾」还是
// 「什么都不变」——失败时已经统一 toast 过了，抛出去反而每处都得再包一层。

import { tr } from "./i18nContext";
import { toastError, toastOk } from "./toast";

function legacyCopy(text: string): boolean {
  const ta = document.createElement("textarea");
  ta.value = text;
  // 不能 display:none —— 那选不中，execCommand 会失败。
  ta.style.position = "fixed";
  ta.style.top = "0";
  ta.style.left = "0";
  ta.style.opacity = "0";
  document.body.appendChild(ta);
  ta.select();
  const ok = document.execCommand("copy");
  ta.remove();
  return ok;
}

export async function copyText(
  text: string,
  okMessage: string | null = tr("已复制", "Copied"),
): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) {
      try {
        await navigator.clipboard.writeText(text);
      } catch {
        // 权限/焦点问题 → 回退到 execCommand，还是不行才算失败。
        if (!legacyCopy(text)) throw new Error(tr("复制失败", "Copy failed"));
      }
    } else if (!legacyCopy(text)) {
      throw new Error(tr("复制失败", "Copy failed"));
    }
    // `null` = 调用方自己在按钮上给了反馈（变成对勾），不用再弹一条 toast。
    if (okMessage !== null) toastOk(okMessage);
    return true;
  } catch (e) {
    toastError(e);
    return false;
  }
}
