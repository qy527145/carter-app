// 长消息默认收起，点一下展开。
//
// 长提示词（贴进去的日志、整段需求、几页说明）在对话里会变成一堵墙：往下翻要划好几
// 屏，回看时更是把上下文全挤走。收起来并不丢东西 —— 顶部那几行就够认出「这是哪一句」，
// 要读全文再点开。
//
// 收起的高度是**量出来的**而不是按字数猜的：同样 300 字，一行代码和一段中文的行数
// 差得很远。只量正文本身（`children`），上下文卡片与引文不进这个盒子 —— 它们是这句话
// 的附件，收起正文时不该跟着一起消失。
//
// 淡出那一层用气泡自己的底色，所以在 `bg-bubble` 上才有意义（用户气泡与插话气泡
// 都是它）。
//
// 单独一个文件，是因为它同时被 `turns.tsx`（用户轮）与 `fragments.tsx`（一轮中间的
// 插话）用，而那两者本来就互相引用 —— 放在任一边都会绕出一圈。

import { ChevronRight } from "lucide-react";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";

/** 默认收到多高：约 12 行 —— 够看清一段话，又不至于让一整屏都是它。 */
const COLLAPSE_H = 288;

export function CollapsibleBody({
  children,
  estimate = false,
}: {
  children: ReactNode;
  /**
   * 一上来就按「太高了」画。
   *
   * 屏幕外那几轮套着 `content-visibility: auto`，浏览器跳过它们的布局 —— 挂载时量到
   * 的高度是估算值，一条很长的消息会先按原样铺开，等滚进视野量准了才收起来，那一下
   * 整段对话会往上蹿一截。调用方知道自己这段文字有多长，先按字数猜一下，量准之后再
   * 以量到的为准。
   */
  estimate?: boolean;
}) {
  const t = useT();
  const ref = useRef<HTMLDivElement>(null);
  const [over, setOver] = useState(estimate);
  const [open, setOpen] = useState(false);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const check = () => setOver(el.scrollHeight > COLLAPSE_H + 4);
    check();
    // 图片是后来才解码出来的，正文会跟着变高 —— 只量一次会把「带图的长消息」漏掉。
    const ro = new ResizeObserver(check);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const collapsed = over && !open;
  return (
    <>
      <div className="relative">
        <div
          style={collapsed ? { maxHeight: COLLAPSE_H } : undefined}
          className={collapsed ? "overflow-hidden" : ""}
        >
          <div ref={ref}>{children}</div>
        </div>
        {collapsed && (
          <div
            aria-hidden
            className="pointer-events-none absolute inset-x-0 bottom-0 h-10 bg-gradient-to-t from-bubble via-bubble/70 to-transparent"
          />
        )}
      </div>
      {over && (
        <button
          type="button"
          onClick={() => setOpen((o) => !o)}
          aria-expanded={open}
          className="carter-press relative mt-1 flex items-center gap-0.5 rounded px-1 py-0.5 text-[11px] text-dim transition-colors hover:bg-ink/10 hover:text-ink"
        >
          <ChevronRight
            size={11}
            className={`shrink-0 transition-transform duration-200 ${open ? "-rotate-90" : "rotate-90"}`}
          />
          {open ? t("turn.collapseMessage") : t("turn.expandMessage")}
        </button>
      )}
    </>
  );
}
