// 「用量」设置页：这一段时间花了多少、都花在哪儿。
//
// 数据来自 `usage/log.jsonl`（每轮一行，见 core 的 `usage.rs::summary`）：底栏那条
// 统计只跟着当前会话走，跨会话、跨天、跨模型的总账只有这个文件知道。
//
// 图不引第三方库：三十根柱子、一层同色渐变，用 div 就是最好的实现 ——
// 一个图表库为这点东西要多打包几百 KB，还要处理它的主题变量。

import { useState } from "react";
import { Card, Section } from "../../components/ui/Panel";
import { usageSummary } from "../../lib/api";
import { fmtNumber, fmtTokens } from "../../lib/format";
import { useAsync } from "../../lib/useAsync";
import { AsyncBody, PageIntro, PageTitle } from "./AsyncBody";

const RANGES = [
  { days: 7, label: "7 天" },
  { days: 30, label: "30 天" },
  { days: 90, label: "90 天" },
] as const;

/** 金额：不到一分的地方也要有数，否则一整列全是 $0.00。 */
function money(v: number): string {
  if (v === 0) return "$0";
  return v < 1 ? `$${v.toFixed(3)}` : `$${v.toFixed(2)}`;
}

export function UsagePage() {
  const [days, setDays] = useState<number>(30);
  const usage = useAsync(() => usageSummary(days), [days]);

  return (
    <>
      <PageTitle id="usage" fallback="用量" className="mb-4" />

      <PageIntro>
        每跑完一轮就记一行：什么时候、哪个模型、多少 token、花了多少钱（
        <span className="mono">~/.carter-app/usage/log.jsonl</span>
        ）。底栏那条统计只算当前这条对话；这里是把所有对话加起来的总账。 明细保留 120
        天，超过后随文件滚动清掉。子 agent 与压缩摘要的请求另算，不进这份账。
      </PageIntro>

      <Section
        title="总账"
        action={
          <div className="flex items-center gap-1">
            {RANGES.map((r) => (
              <button
                key={r.days}
                onClick={() => setDays(r.days)}
                className={`rounded-md px-2 py-0.5 text-xs transition-colors ${
                  days === r.days ? "bg-ink/10 text-ink" : "text-dim hover:text-ink"
                }`}
              >
                {r.label}
              </button>
            ))}
          </div>
        }
      >
        <Card>
          <AsyncBody state={usage} empty={null}>
            {(u) => {
              const peak = Math.max(...u.days.map((d) => d.cost), 0);
              return (
                <>
                  <div className="flex flex-wrap items-baseline gap-x-6 gap-y-2">
                    <Figure label="花费" value={money(u.total_cost)} />
                    <Figure label="Token" value={fmtTokens(u.total_tokens)} />
                    <Figure label="轮次" value={fmtNumber(u.turns)} />
                    <Figure label="会话" value={fmtNumber(u.sessions)} />
                  </div>

                  {/* 只有真的有账时才画图：一条平线不如不画。 */}
                  {peak > 0 ? (
                    <div className="mt-4 flex h-24 items-end gap-[2px]">
                      {u.days.map((d) => (
                        <div
                          key={d.day}
                          title={`${d.day} · ${money(d.cost)} · ${fmtTokens(d.tokens)} token`}
                          className="group relative min-w-0 flex-1"
                        >
                          <div
                            className="w-full rounded-sm bg-accent/70 transition-colors group-hover:bg-accent"
                            style={{
                              height: `${Math.max((d.cost / peak) * 96, d.cost > 0 ? 2 : 0)}px`,
                            }}
                          />
                        </div>
                      ))}
                    </div>
                  ) : (
                    <div className="mt-4 text-xs text-dim">这段时间还没有记账。</div>
                  )}
                  <div className="mt-1 flex justify-between text-[10px] text-dim">
                    <span>{u.days[0]?.day}</span>
                    <span>{u.days[u.days.length - 1]?.day}</span>
                  </div>
                </>
              );
            }}
          </AsyncBody>
        </Card>
      </Section>

      <Section title="按模型">
        <Card>
          <AsyncBody state={usage} empty={<div className="text-xs text-dim">还没有记账。</div>}>
            {(u) => {
              const top = Math.max(...u.models.map((m) => m.cost), 0);
              return (
                <ul className="divide-y divide-edge">
                  {u.models.map((m) => (
                    <li key={m.model} className="py-2 first:pt-0 last:pb-0">
                      <div className="flex items-baseline gap-3">
                        <span className="mono min-w-0 flex-1 truncate text-xs text-ink">
                          {m.model}
                        </span>
                        <span className="shrink-0 text-[10px] text-dim">
                          {fmtNumber(m.turns)} 轮 · {fmtTokens(m.tokens)} token
                        </span>
                        <span className="w-16 shrink-0 text-right text-xs tabular-nums">
                          {money(m.cost)}
                        </span>
                      </div>
                      <div className="mt-1 h-1 overflow-hidden rounded-full bg-ink/5">
                        <div
                          className="h-full rounded-full bg-accent/60"
                          style={{ width: `${top > 0 ? (m.cost / top) * 100 : 0}%` }}
                        />
                      </div>
                    </li>
                  ))}
                </ul>
              );
            }}
          </AsyncBody>
        </Card>
      </Section>
    </>
  );
}

function Figure({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <div className="text-[10px] uppercase tracking-wide text-dim">{label}</div>
      <div className="mt-0.5 text-lg tabular-nums text-ink">{value}</div>
    </div>
  );
}
