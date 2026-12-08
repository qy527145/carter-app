// 语音输入：配置一个 OpenAI 兼容的转写接口。
//
// 为什么单独一页而不是塞进「渠道」：渠道是给对话用的模型接入，转写是另一条
// 完全独立的通道（可以指向本地 whisper.cpp 服务）。混在一起会让人以为它跟
// 默认模型绑定。
//
// 隐私边界写在页面上：音频只发到这里的地址，本应用不中转、不落盘。
//
// 「测试」按钮测的是**输入框里这份还没保存的配置**：用内置提示音走一遍完整请求，
// 先把地址/密钥/模型名测通。不依赖麦克风权限 —— 用户卡在配置上时，不该先被
// 权限问题挡一道；识别质量由输入框上那个麦克风自己回答。

import { Loader2 } from "lucide-react";
import { useState } from "react";
import { Button } from "../../components/ui/Button";
import { Input } from "../../components/ui/Input";
import { Card, Section } from "../../components/ui/Panel";
import { type SttTestOutcome, setAppSettings, testStt } from "../../lib/api";
import { toastError, toastOk } from "../../lib/toast";
import { sttEndpoint } from "../../lib/voice";
import { useStore } from "../../store";
import { PageIntro } from "./AsyncBody";

export function VoicePage() {
  const settings = useStore((s) => s.settings);
  const setSettings = useStore((s) => s.setSettings);
  const [base, setBase] = useState(settings?.stt_base_url ?? "");
  const [model, setModel] = useState(settings?.stt_model ?? "whisper-1");
  const [key, setKey] = useState(settings?.stt_api_key ?? "");
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [result, setResult] = useState<SttTestOutcome | null>(null);

  if (!settings) return null;

  const resolved = sttEndpoint(base);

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

  const runTest = async () => {
    setTesting(true);
    setResult(null);
    try {
      // 传输入框里的值，不是已保存的值 —— 测试的意义就是「先试再存」。
      setResult(await testStt(base, model, key));
    } catch (e) {
      toastError(e);
    } finally {
      setTesting(false);
    }
  };

  return (
    <>
      <h1 className="mb-4 text-[16px] font-semibold">语音</h1>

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
                onChange={(e) => {
                  setBase(e.target.value);
                  setResult(null);
                }}
                placeholder="https://api.openai.com/v1"
                className="mono"
              />
              <span className="mt-1 block text-[11px] text-dim/80">
                {resolved ? (
                  <>
                    会请求 <span className="mono">{resolved}</span>
                    <br />
                    地址写到 <span className="mono">/v1</span> 为止即可； 已经填了{" "}
                    <span className="mono">/audio/transcriptions</span> 就原样用。
                  </>
                ) : (
                  <>
                    会请求 <span className="mono">{"{地址}"}/v1/audio/transcriptions</span>
                    ；本地服务可以直接填完整地址。
                  </>
                )}
              </span>
            </label>
            <label className="block">
              <span className="mb-1 block text-xs text-dim">模型</span>
              <Input
                value={model}
                onChange={(e) => {
                  setModel(e.target.value);
                  setResult(null);
                }}
                placeholder="whisper-1"
                className="mono"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-xs text-dim">API Key（本地服务可留空）</span>
              <Input
                type="password"
                value={key}
                onChange={(e) => {
                  setKey(e.target.value);
                  setResult(null);
                }}
                placeholder="sk-…"
                className="mono"
              />
            </label>
            <div className="flex items-center gap-2">
              <Button variant="primary" size="sm" disabled={saving} onClick={() => void save()}>
                保存
              </Button>
              <Button size="sm" disabled={testing || !base.trim()} onClick={() => void runTest()}>
                {testing ? (
                  <>
                    <Loader2 className="mr-1 size-3.5 animate-spin" />
                    测试中
                  </>
                ) : (
                  "测试"
                )}
              </Button>
              <span className="text-[11px] text-dim">
                保存后立刻生效，不用重启。录音格式跟着浏览器走（通常 webm/opus）。
              </span>
            </div>
            {result && <TestResult outcome={result} />}
          </div>
        </Card>
      </Section>
    </>
  );
}

/**
 * 测试结果。失败时同时显示实际打到的地址与后端原话 —— 「地址拼错了」和
 * 「密钥不对」在界面上必须一眼能分开，否则用户只能靠猜。
 */
function TestResult({ outcome }: { outcome: SttTestOutcome }) {
  const ok = outcome.ok;
  return (
    <div
      className={
        ok
          ? "rounded-lg bg-ok/10 px-3 py-2 text-[11px] text-ok"
          : "rounded-lg bg-danger/10 px-3 py-2 text-[11px] text-danger"
      }
    >
      <div className="flex items-baseline gap-2">
        <span className="font-medium">{ok ? "接口可用" : "没通"}</span>
        <span className="text-dim">
          {outcome.model} · {outcome.latency_ms} ms
        </span>
      </div>
      <div className="mono mt-0.5 break-all text-dim">{outcome.endpoint}</div>
      {ok ? (
        <div className="mt-1">
          {outcome.text ? (
            <>
              样本说的是「<span className="text-ink">{outcome.sample_text}</span>
              」，转写回来「<span className="text-ink">{outcome.text}</span>」
            </>
          ) : (
            "服务正常应答，但没认出样本里的话。地址和密钥是通的，识别效果点输入框上的麦克风再看。"
          )}
        </div>
      ) : (
        <div className="mt-1 whitespace-pre-wrap">{outcome.error}</div>
      )}
    </div>
  );
}
