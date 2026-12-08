// 输入框上方的弹出菜单：`/` 命令与 `@` 文件共用同一套形状与键盘行为。
//
// 单独成文件是因为 Composer 本身已经很长：菜单的样子（彩色图标块、等宽路径、
// 右侧小标签）与输入框的状态机是两件事，改一边不用翻另一边。

import type { LucideIcon } from "lucide-react";
import {
  CircleHelp,
  Cpu,
  Download,
  FolderOpen,
  GitFork,
  MessageSquarePlus,
  MessagesSquare,
  Settings,
  Shrink,
  Target,
} from "lucide-react";
import { useEffect, useRef } from "react";
import { Glyph } from "../toolcards/ToolCard";

export type Tone = "blue" | "green" | "orange" | "violet" | "pink";

export type MenuItem = {
  /** 选中后要插进文本的东西（`/name ` 或 `@path `）。 */
  insert: string;
  label: string;
  hint?: string;
  onPick?: () => void;
  /** 左侧的彩色图标块。斜杠命令每条一个，`@` 引用按文件 / 目录区分。 */
  icon?: LucideIcon;
  tone?: Tone;
  /** 名字用等宽字体（文件路径要对齐着看；命令名是词，不需要）。 */
  mono?: boolean;
  /** 右侧的小标签（「自定义」）。 */
  badge?: string;
};

/**
 * 内置命令各自的图标与色调。
 *
 * 菜单里一眼要分出「这条做什么」—— 一列 `/xxx` 纯文本只能逐字读。色调按动作的性质分：
 * 会话类（新建、派生）蓝、上下文类（压缩、目标）紫、环境类（模型、目录）橙、
 * 其余（导出、设置、帮助）绿。与 `GUI_BUILTINS` 同一份名单，缺了的退回通用图标。
 */
export const COMMAND_ICONS: Record<string, { icon: LucideIcon; tone: Tone }> = {
  new: { icon: MessageSquarePlus, tone: "blue" },
  fork: { icon: GitFork, tone: "blue" },
  btw: { icon: MessagesSquare, tone: "blue" },
  side: { icon: MessagesSquare, tone: "blue" },
  goal: { icon: Target, tone: "violet" },
  compact: { icon: Shrink, tone: "violet" },
  model: { icon: Cpu, tone: "orange" },
  cwd: { icon: FolderOpen, tone: "orange" },
  export: { icon: Download, tone: "green" },
  settings: { icon: Settings, tone: "green" },
  help: { icon: CircleHelp, tone: "green" },
};

export function Popup({
  title,
  items,
  active,
  onPick,
}: {
  title: string;
  items: MenuItem[];
  active: number;
  onPick: (item: MenuItem) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  // 键盘上下移动时把选中项滚进视野，否则超过一屏就看不见自己在选什么。
  // biome-ignore lint/correctness/useExhaustiveDependencies: active 是「选中项变了」的触发信号，正文靠 DOM 查询
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>('[data-active="true"]')?.scrollIntoView({
      block: "nearest",
    });
  }, [active]);

  if (items.length === 0) return null;
  return (
    <div
      ref={ref}
      className="absolute bottom-full left-0 z-30 mb-2 max-h-64 w-[22rem] max-w-full overflow-y-auto rounded-lg bg-card py-1 shadow-lift"
    >
      <div className="px-3 pb-1 pt-1.5 text-[10px] font-medium uppercase tracking-wider text-dim">
        {title}
      </div>
      {items.map((it, i) => (
        <button
          // biome-ignore lint/suspicious/noArrayIndexKey: 菜单项由输入内容实时生成，插入文本可能重复
          key={`${it.insert}-${i}`}
          data-active={i === active}
          // 用 pointerdown 而不是 click：click 之前输入框会先失焦，
          // 而失焦会关掉菜单，于是这一下永远点不中。
          onPointerDown={(e) => {
            e.preventDefault();
            onPick(it);
          }}
          className={`flex w-full items-center gap-2 px-3 py-1.5 text-left transition-colors ${
            i === active ? "bg-base" : "hover:bg-ink/5"
          }`}
        >
          {it.icon && (
            <Glyph tone={it.tone ?? "blue"}>
              <it.icon size={12} />
            </Glyph>
          )}
          <span
            className={`min-w-0 truncate text-xs text-ink ${
              it.mono ? "mono flex-1" : "shrink-0 font-medium"
            }`}
          >
            {it.label}
          </span>
          {it.hint && (
            <span
              className={`min-w-0 truncate text-[11px] text-dim ${
                it.mono ? "max-w-[55%] shrink-0" : "flex-1"
              }`}
            >
              {it.hint}
            </span>
          )}
          {it.badge && (
            <span className="shrink-0 rounded bg-ink/5 px-1 py-px text-[10px] text-dim">
              {it.badge}
            </span>
          )}
        </button>
      ))}
    </div>
  );
}

// ---------------------------------------------------------------------------
// 图片附件
// ---------------------------------------------------------------------------

/** 一张已粘贴图片的缩略图。 */
