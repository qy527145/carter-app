// 语音输入：配置一个 OpenAI 兼容的转写接口。
//
// 为什么单独一页而不是塞进「渠道」：渠道是给对话用的模型接入，转写是另一条
// 完全独立的通道（可以指向本地 whisper.cpp 服务）。混在一起会让人以为它跟
// 默认模型绑定。
//
// 隐私边界写在页面上：音频只发到这里的地址，本应用不中转、不落盘。

import { useState } from "react";
import { Button } from "../../components/ui/Button";
import { Input } from "../../components/ui/Input";
import { Card, Section } from "../../components/ui/Panel";
import { setAppSettings } from "../../lib/api";
import { toastError, toastOk } from "../../lib/toast";
import { useStore } from "../../store";
import { PageIntro, PageTitle } from "./AsyncBody";

export function VoicePage() {
  const settings = useStore((s) => s.settings);
  const setSettings = useStore((s) => s.setSettings);
  const [base, setBase] = useState(settings?.stt_base_url ?? "");
  const [model, setModel] = useState(settings?.stt_model ?? "whisper-1");
  const [key, setKey] = useState(settings?.stt_api_key ?? "");
  const [saving, setSaving] = useState(false);

  if (!settings) return null;

  const save = async () => {
    const next = {
      ...settings,
      stt_base_url: base.trim(),
      stt_model: model.trim() || "whisper-1",
      stt_api_key: key.trim(),
    };
    setSettings(next);
    setSaving(true);
    try {
      await setAppSettings(next);
      toastOk(next.stt_base_url ? "已保存，输入框上会出现麦克风" : "已关闭语音输入");
    } catch (e) {
      toastError(e);
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <PageTitle id="voice" fallback="语音" className="mb-4" />

      <PageIntro>
        输入框右下角的麦克风把录到的话转成文字，追加到当前草稿末尾。转写走
        <strong className="font-medium text-ink">你自己配的</strong> OpenAI 兼容接口 ——
        音频只从这台机器直接发到下面这个地址，本应用不中转、不落盘。留空即关闭，
        输入框上不会出现麦克风。
      </PageIntro>

      <Section title="转写接口">
        <Card>
          <div className="space-y-3">
            <label className="block">
              <span className="mb-1 block text-xs text-dim">接口地址</span>
              <Input
                value={base}
                onChange={(e) => setBase(e.target.value)}
                placeholder="https://api.openai.com/v1"
                className="mono"
              />
              <span className="mt-1 block text-[11px] text-dim/80">
                会请求 <span className="mono">{"{地址}"}/audio/transcriptions</span>
                ；本地服务可以直接填完整地址。
              </span>
            </label>
            <label className="block">
              <span className="mb-1 block text-xs text-dim">模型</span>
              <Input
                value={model}
                onChange={(e) => setModel(e.target.value)}
                placeholder="whisper-1"
                className="mono"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-xs text-dim">API Key（本地服务可留空）</span>
              <Input
                type="password"
                value={key}
                onChange={(e) => setKey(e.target.value)}
                placeholder="sk-…"
                className="mono"
              />
            </label>
            <div className="flex items-center gap-2">
              <Button variant="primary" size="sm" disabled={saving} onClick={() => void save()}>
                保存
              </Button>
              <span className="text-[11px] text-dim">
                保存后立刻生效，不用重启。录音格式跟着浏览器走（通常 webm/opus）。
              </span>
            </div>
          </div>
        </Card>
      </Section>
    </>
  );
}
