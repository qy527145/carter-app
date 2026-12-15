// 卡片式消息的右键菜单：秘书写进对话的汇报 / 简报 / 请示 / 推送，以及旧格式的
// 汇报卡。
//
// 普通对话里的回答与提问在 `turns.tsx` 自己接右键 —— 它们除了复制还有重试、分叉
// 这些整轮动作。这些卡片没有动作行，右键一直是 WebKit 的默认菜单：选了字也只能
// 「复制」，读一段、引一段都要自己想办法。这里补上同一套。
//
// 作用对象是**选中的那一段**：引用、复制、朗读都只碰选中的字。没选中时才轮到
// 整张卡的正文。朗读也一样 —— 圈出了哪几句就是在说「读这几句」，没有圈才是
// 从头读到尾（与 `turns.tsx` 的朗读按钮同一个口径）。
//
// 朗读的播放 id 分两个：整段一个、选中一个。共用一个的话，读着选中那段时，
// 卡片上「朗读」的状态会串成「正在读」，标签跟着变成「停止朗读」，点下去却是
// 换一段读 —— 标签和行为对不上。

import { Copy, Quote, Volume2 } from "lucide-react";
import { useId } from "react";
import { copyText } from "../../lib/clipboard";
import { useT } from "../../lib/i18n";
import { speak, useSpeak } from "../../lib/voice/speak";
import { useStore } from "../../store";
import {
  hasSelection,
  isEditableTarget,
  type MenuEntry,
  selectionIn,
  selectionText,
  useContextMenu,
} from "../ui/ContextMenu";

/**
 * 朗读配置好了没有。
 *
 * 与回答下面那个按钮、输入框上的麦克风同一条规矩：没配就不出现，而不是给一个
 * 点下去只会报错的菜单项。`tts_enabled` 是用户的总开关，密钥与地址是能力本身。
 */
export function useSpeakReady(): boolean {
  const settings = useStore((s) => s.settings);
  return (
    !!settings?.tts_enabled && !!settings.tool_api_key.trim() && !!settings.tool_api_base_url.trim()
  );
}

/**
 * 给一张卡片的根元素挂上右键菜单，返回的 handler 直接给 `onContextMenu`。
 *
 * `text` 是整张卡的正文 —— 没有选中文字时复制 / 朗读的就是它。传空字符串也行：
 * 那种卡片（只有标题）就只在选中文字时给菜单。
 */
export function useMessageMenu(text: string): (e: React.MouseEvent<HTMLElement>) => void {
  const t = useT();
  const menu = useContextMenu();
  const quoteToComposer = useStore((s) => s.quoteToComposer);
  const speakReady = useSpeakReady();
  const fullId = useId();
  const pickId = `${fullId}:pick`;
  const full = useSpeak(fullId);
  const pick = useSpeak(pickId);
  const body = text.trim();

  return (e) => {
    // 卡片里的输入框（请示的答复框）右键是剪切 / 粘贴，别抢。
    if (isEditableTarget(e.target)) return;
    const picked = selectionIn(e.currentTarget) ? selectionText() : null;
    // 没有选中、或者选在了别处：交给系统菜单（用户要的可能是复制别处那段）。
    if (!picked && (hasSelection() || !body)) return;

    const entries: MenuEntry[] = [];
    if (picked) {
      entries.push(
        {
          label: t("turn.quoteSelection"),
          icon: <Quote size={12} />,
          onSelect: () => quoteToComposer(picked),
        },
        {
          label: t("turn.copySelection"),
          icon: <Copy size={12} />,
          onSelect: () => void copyText(picked),
        },
      );
      if (speakReady) {
        entries.push({
          label: pick.status !== "idle" ? t("turn.stopSpeaking") : t("turn.speakSelection"),
          icon: <Volume2 size={12} />,
          onSelect: () => void speak(pickId, picked),
        });
      }
      if (body) entries.push("separator");
    }
    if (body) {
      entries.push({
        label: t("turn.copyAll"),
        icon: <Copy size={12} />,
        onSelect: () => void copyText(body),
      });
      // 选中了就只读选中那段（见模块头）；没选中才是整张卡。
      if (speakReady && !picked) {
        entries.push({
          label: full.status !== "idle" ? t("turn.stopSpeaking") : t("turn.speak"),
          icon: <Volume2 size={12} />,
          onSelect: () => void speak(fullId, body),
        });
      }
    }
    if (entries.length === 0) return;
    e.preventDefault();
    menu.open({ x: e.clientX, y: e.clientY }, entries);
  };
}
