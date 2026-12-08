// 扩展：不执行代码的两条界面扩展路径。
//
// 为什么不做插件 API：能跑脚本的插件要沙箱、要权限模型、要版本契约，而这里真正
// 需要的只是「多一个入口」和「改一点样式」。前者用快捷动作（一句话 + 一段提示词），
// 后者用一张 custom.css —— 两者用户都读得懂，改坏了也能自己撤回。
//
// 这两条都不碰模型与工具：动作只是把文字填进输入框，样式只覆盖外观。

import { useState } from "react";
import { Button } from "../../components/ui/Button";
import { Card, Section } from "../../components/ui/Panel";
import { type QuickAction, setAppSettings } from "../../lib/api";
import { toastError, toastOk } from "../../lib/toast";
import { useStore } from "../../store";
import { PageIntro, PageTitle } from "./AsyncBody";

/** 文本 ↔ 动作列表：一行一条，`标题 | 提示词`。竖线比 JSON 更适合手写。 */
function parseActions(text: string): QuickAction[] {
  return text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith("#"))
    .map((line) => {
      const at = line.indexOf("|");
      if (at < 0) return { title: line, prompt: line };
      return { title: line.slice(0, at).trim(), prompt: line.slice(at + 1).trim() };
    })
    .filter((a) => a.title && a.prompt);
}

function formatActions(actions: QuickAction[]): string {
  return actions.map((a) => `${a.title} | ${a.prompt}`).join("\n");
}

export function ExtensionsPage() {
  const settings = useStore((s) => s.settings);
  const setSettings = useStore((s) => s.setSettings);
  const appHome = useStore((s) => s.appInfo?.app_home ?? "~/.carter-app");
  const [draft, setDraft] = useState(() => formatActions(settings?.quick_actions ?? []));
  const [saving, setSaving] = useState(false);

  if (!settings) return null;

  const parsed = parseActions(draft);

  const save = async () => {
    const next = { ...settings, quick_actions: parsed };
    setSettings(next);
    setSaving(true);
    try {
      await setAppSettings(next);
      toastOk(parsed.length ? `已保存 ${parsed.length} 个快捷动作` : "已清空快捷动作");
    } catch (e) {
      toastError(e);
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <PageTitle id="extensions" fallback="扩展" className="mb-4" />

      <PageIntro>
        两条不执行脚本的扩展路径：给命令面板加动作、给界面加样式。都不碰模型与工具，
        改错了自己就能撤回。
      </PageIntro>

      <Section title="快捷动作">
        <Card>
          <p className="mb-2 text-[11px] leading-relaxed text-dim">
            一行一条，写成 <span className="mono">标题 | 提示词</span>。在命令面板（
            <span className="mono">⌘P</span> / <span className="mono">Ctrl+P</span>
            ）里选中后，提示词会填进输入框 —— 先看一眼、改一改再发，不会替你按下发送。
          </p>
          <textarea
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            spellCheck={false}
            rows={5}
            placeholder={
              "审一遍改动 | 看我这一轮的改动，指出风险\n写周报 | 把本周完成的事情整理成周报"
            }
            className="mono block w-full resize-y rounded-lg bg-elevated px-3 py-2 text-xs text-ink outline-none placeholder:text-dim/50"
          />
          <div className="mt-2 flex items-center gap-2">
            <Button variant="primary" size="sm" disabled={saving} onClick={() => void save()}>
              保存
            </Button>
            <span className="text-[11px] text-dim">
              {parsed.length ? `当前会生效 ${parsed.length} 条` : "留空即关闭"}
            </span>
          </div>
        </Card>
      </Section>

      <Section title="自定义样式">
        <Card>
          <p className="text-[11px] leading-relaxed text-dim">
            在 <span className="mono">{appHome}/custom.css</span> 里写
            CSS，启动时会注入界面。只覆盖样式、不执行脚本；删掉文件就恢复原样。
            适合调字号、间距，或者把某一处颜色换成自己的。
          </p>
        </Card>
      </Section>
    </>
  );
}
