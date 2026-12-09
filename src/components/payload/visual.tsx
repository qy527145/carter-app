// 「可视化」页：把一次交换的字节**解回 IR** 之后按语义渲染。
//
// 一次**只画一侧**：`side` 说画请求还是响应。这是「请求 / 响应」页签在视图里的
// 落点 —— 请求常常几万字（系统提示词 + 工具 + 整段历史），响应又可能很长，
// 两块上下堆在一起，看响应要先滚过整个请求。分成两页各自满屏，切换是一次换向。
//
// 数据来自后端的 `inspect_exchange`（`crates/carter-app-core/src/inspect.rs`），
// 那里用的是与真实链路同一套 codec，所以这里显示的就是模型实际收到/说出的内容。
// 解不开时不白屏：把原因顶出来并指向「原始」页。

import { Lock } from "lucide-react";
import type {
  BlockView,
  InspectedExchange,
  InspectedRequest,
  InspectedResponse,
  StreamStats,
  UsageView,
} from "../../lib/api";
import { fmtMs, fmtNumber } from "../../lib/format";
import { tr } from "../../lib/i18nContext";
import { BlockList, MessageCard, ToolCard } from "./blocks";
import { EventStream } from "./EventStream";
import {
  Chips,
  CopyButton,
  Direction,
  HeadersTable,
  LongText,
  Pill,
  Section,
  type Side,
} from "./kit";

// ---------------------------------------------------------------------------
// 请求
// ---------------------------------------------------------------------------

function RequestBlocks({ req }: { req: InspectedRequest }) {
  return (
    <div className="space-y-2">
      <Section
        title={tr("请求参数", "Request parameters")}
        count={tr(`${req.params.length} 项`, `${req.params.length}`)}
      >
        <Chips items={req.params} />
      </Section>

      {req.system && (
        <Section
          title={tr("系统提示词", "System prompt")}
          count={tr(`${fmtNumber(req.system.length)} 字`, `${fmtNumber(req.system.length)} chars`)}
          defaultOpen={false}
          action={
            <CopyButton text={req.system} title={tr("复制系统提示词", "Copy system prompt")} />
          }
        >
          <LongText text={req.system} limit={2000} />
        </Section>
      )}

      <Section
        title={tr("工具", "Tools")}
        count={tr(`${req.tools.length} 个`, `${req.tools.length}`)}
        defaultOpen={req.tools.length > 0 && req.tools.length <= 8}
      >
        {req.tools.length === 0 ? (
          <div className="text-xs text-dim">
            {tr(
              "这次请求没带工具（模型调用不了任何工具）。",
              "No tools in this request, so the model cannot call any.",
            )}
          </div>
        ) : (
          req.tools.map((t) => <ToolCard key={t.name} tool={t} />)
        )}
      </Section>

      <Section
        title={tr("对话上下文", "Conversation context")}
        count={tr(`${req.messages.length} 条`, `${req.messages.length}`)}
        // 上下文往往是整个请求里最长的一段；默认收起时至少给个头尾。
        defaultOpen={req.messages.length <= 6}
      >
        <div className="space-y-1.5">
          {req.messages.map((m, i) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: 上下文消息按位置区分（同一段文字可以出现两次），位置就是身份
            <MessageCard key={i} msg={m} index={i} />
          ))}
        </div>
      </Section>

      {req.extra_keys.length > 0 && (
        <Section
          title={tr("其它字段", "Other fields")}
          count={tr(
            `${req.extra_keys.length} 个（协议原生、未建模）`,
            `${req.extra_keys.length} (native to the protocol, not modelled)`,
          )}
          defaultOpen={false}
        >
          <div className="flex flex-wrap gap-1.5">
            {req.extra_keys.map((k) => (
              <span key={k} className="rounded bg-base px-1.5 py-0.5 mono text-[11px] text-ink">
                {k}
              </span>
            ))}
          </div>
          <div className="text-[11px] text-dim">
            值和整份请求体在「格式化」页里看 —— 这里只说明还有别的字段。
          </div>
        </Section>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// 响应
// ---------------------------------------------------------------------------

/** token 明细。缓存单独列 —— 它是省钱与否的关键。 */
function UsagePanel({ usage }: { usage: UsageView }) {
  const totalIn = usage.input_tokens + usage.cache_read_tokens;
  const hitRate = totalIn > 0 ? usage.cache_read_tokens / totalIn : 0;
  const rows: [string, number, string?][] = [
    [tr("输入（未命中缓存）", "Input (cache miss)"), usage.input_tokens],
    [
      tr("输入（缓存命中）", "Input (cache hit)"),
      usage.cache_read_tokens,
      tr("按更低的倍率计费", "Billed at a lower rate"),
    ],
    [tr("缓存写入", "Cache write"), usage.cache_write_tokens],
    [tr("输出", "Output"), usage.output_tokens],
    [tr("思考", "Thinking"), usage.thinking_tokens, tr("含在输出里", "Included in output")],
  ];
  return (
    <div className="space-y-2">
      <div className="grid grid-cols-2 gap-x-4 gap-y-1 text-xs sm:grid-cols-3">
        {rows.map(([label, value, hint]) => (
          <div key={label} className="flex items-center justify-between gap-2">
            <span className="text-dim" title={hint}>
              {label}
            </span>
            <span className="tabular-nums text-ink">{fmtNumber(value)}</span>
          </div>
        ))}
      </div>
      {totalIn > 0 && (
        <div className="space-y-1">
          <div className="flex justify-between text-[11px] text-dim">
            <span>{tr("输入里命中缓存的比例", "Share of input from cache")}</span>
            <span className="tabular-nums">
              {usage.cache_read_tokens} / {totalIn}（{(hitRate * 100).toFixed(1)}%）
            </span>
          </div>
          <div className="h-1.5 overflow-hidden rounded-full bg-edge">
            <div
              className="h-full bg-[var(--ok)]"
              style={{ width: `${Math.min(100, hitRate * 100)}%` }}
            />
          </div>
        </div>
      )}
    </div>
  );
}

/**
 * 流式有多碎。
 *
 * 只给统计，**不铺事件** —— 事件在下面那个「事件流」区里，按需点开。
 * 这一行存在的意义是回答「上游吐了多少次」，那是判断"卡不卡"的线索之一。
 */
function StreamSummary({ stats }: { stats: StreamStats }) {
  if (!stats.streaming)
    return (
      <div className="text-[11px] text-dim">{tr("非流式响应。", "Non-streaming response.")}</div>
    );
  return (
    <div className="flex flex-wrap items-center gap-2 text-[11px] text-dim">
      <span className="tabular-nums">
        {tr(`${fmtNumber(stats.events)} 个 SSE 事件`, `${fmtNumber(stats.events)} SSE events`)}
      </span>
      <span className="tabular-nums">
        {tr(
          `· ${fmtNumber(stats.frames)} 个网络字节块`,
          `· ${fmtNumber(stats.frames)} network chunks`,
        )}
      </span>
      {stats.event_kinds.slice(0, 4).map((k) => (
        <span key={k.name} className="rounded bg-bubble px-1 mono">
          {k.name} × {fmtNumber(k.count)}
        </span>
      ))}
    </div>
  );
}

function ResponseBlocks({
  resp,
  stats,
  raw,
  live,
}: {
  resp: InspectedResponse | null;
  stats: StreamStats;
  raw: string;
  live: boolean;
}) {
  const answer = (resp?.blocks ?? [])
    .filter((b): b is Extract<BlockView, { kind: "text" }> => b.kind === "text")
    .map((b) => b.text)
    .join("\n\n")
    .trim();

  return (
    <div className="space-y-2">
      <Section
        title={tr("响应内容", "Response content")}
        count={resp?.finish ?? undefined}
        action={
          answer ? (
            <CopyButton text={answer} title={tr("复制回答正文", "Copy the answer")} />
          ) : undefined
        }
      >
        {resp ? (
          <BlockList blocks={resp.blocks} />
        ) : (
          <div className="text-xs text-dim">{tr("（没有解析出内容）", "(no content parsed)")}</div>
        )}
        <StreamSummary stats={stats} />
        {resp?.usage && (
          <div className="rounded bg-base p-2">
            <div className="mb-1.5 text-[11px] font-medium text-dim">
              {tr("Token 消耗", "Token usage")}
            </div>
            <UsagePanel usage={resp.usage} />
          </div>
        )}
      </Section>

      {raw && (
        <Section
          title={tr("事件流", "Event stream")}
          count={tr(
            `${fmtNumber(stats.events)} 个事件（按需查看）`,
            `${fmtNumber(stats.events)} events (on demand)`,
          )}
          defaultOpen={false}
        >
          <div className="flex items-center gap-1.5 text-[11px] text-dim">
            <Lock size={11} />
            {tr(
              "上游真正发出的每一个事件。左边挑一个，右边看它发了什么 —— 正常看报文不必展开。",
              "Every event the provider actually sent. Pick one on the left to see what it carried — usually you need not expand this.",
            )}
          </div>
          <EventStream raw={raw} live={live} />
        </Section>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// 入口
// ---------------------------------------------------------------------------

export type VisualProps = {
  inspected: InspectedExchange | null;
  /** 看哪一半。与「请求 / 响应」页签一致，三个视图共用同一个取值。 */
  side: Side;
  status: number | null;
  ttfbMs: number | null;
  totalMs: number | null;
  /** 流式响应的原始字节（拼好的）。 */
  streamText: string;
  headers: { request: [string, string][]; response: [string, string][] };
  requestBody: string;
  responseBody: string;
  streamError: string | null;
  /** 还在这条请求还在跑。 */
  live: boolean;
};

export function VisualView({
  inspected,
  side,
  status,
  ttfbMs,
  totalMs,
  streamText,
  headers,
  requestBody,
  responseBody,
  streamError,
  live,
}: VisualProps) {
  if (!inspected) {
    return (
      <div className="flex items-center gap-2 py-6 text-xs text-dim">
        <span className="carter-dots">
          <span />
          <span />
          <span />
        </span>
        {tr("正在解读报文…", "Decoding the capture…")}
      </div>
    );
  }

  const statusTone =
    status === null ? undefined : status >= 500 ? "bad" : status >= 400 ? "warn" : "ok";
  const respRaw = streamText || responseBody;

  // 解不开时只对**解不出来的那一侧**提示：上游请求体常常不是它自己的协议
  // （比如 Anthropic 渠道上的探测请求），请求解开了却把响应也指向「原始」页
  // 就白吓人一跳。
  const decodeError = (missing: boolean) =>
    missing && inspected.decode_error ? (
      <div className="rounded-md border border-[var(--warn-border)] bg-[var(--warn-bg)] px-2 py-1.5 text-xs text-tone-orange">
        {inspected.decode_error}
        <div className="mt-1 text-[11px] text-dim">
          {tr(
            "完整字节在「原始」页 —— 那里不做任何解释，能看到上游实际发了什么。",
            "The raw bytes are on the Raw tab, which explains nothing and shows exactly what the provider sent.",
          )}
        </div>
      </div>
    ) : null;

  if (side === "request") {
    return (
      <div className="space-y-3">
        {decodeError(!inspected.request)}
        <Direction
          label={tr("请求", "Request")}
          // URL 已经在详情页顶部一行里了，这里不重复，换成「有多大」。
          headline={tr(
            `${fmtNumber(requestBody.length)} 字符`,
            `${fmtNumber(requestBody.length)} chars`,
          )}
          copy={requestBody}
          meta={
            <>
              <Pill>{inspected.protocol || tr("未知协议", "Unknown protocol")}</Pill>
              {inspected.protocol_guessed && (
                <Pill tone="warn">{tr("协议按 URL 猜的", "Protocol guessed from URL")}</Pill>
              )}
              {inspected.request && <Pill>{inspected.request.model}</Pill>}
              {inspected.request && (
                <Pill>
                  {inspected.request.stream
                    ? tr("流式", "Streaming")
                    : tr("非流式", "Non-streaming")}
                </Pill>
              )}
            </>
          }
        >
          {inspected.request ? (
            <RequestBlocks req={inspected.request} />
          ) : (
            <div className="text-xs text-dim">
              {tr("（请求体没解出来）", "(request body could not be decoded)")}
            </div>
          )}
          <Section
            title={tr("请求头", "Request headers")}
            count={tr(`${headers.request.length} 个`, `${headers.request.length}`)}
            defaultOpen={false}
          >
            <HeadersTable headers={headers.request} />
          </Section>
        </Direction>
      </div>
    );
  }

  return (
    <div className="space-y-3">
      {/* 进行中解不出响应是正常的（还没收到），不该报错。 */}
      {!live && decodeError(!inspected.response)}
      {streamError && (
        <div className="rounded-md border border-[var(--error-border)] bg-[var(--error-bg)] px-2 py-1.5 text-xs text-[var(--danger)]">
          {tr("流内错误：", "In-stream error: ")}
          {streamError}
        </div>
      )}

      <Direction
        label={tr("响应", "Response")}
        headline={
          respRaw
            ? tr(
                `${fmtNumber(respRaw.length)} 字符${streamText ? "（流式）" : ""}`,
                `${fmtNumber(respRaw.length)} chars${streamText ? " (streaming)" : ""}`,
              )
            : tr("还没有响应", "No response yet")
        }
        copy={respRaw || undefined}
        meta={
          <>
            {status !== null && <Pill tone={statusTone}>{status}</Pill>}
            {ttfbMs !== null && (
              <Pill>{tr(`首字节 ${fmtMs(ttfbMs)}`, `TTFB ${fmtMs(ttfbMs)}`)}</Pill>
            )}
            <Pill>
              {totalMs !== null
                ? tr(`总耗时 ${fmtMs(totalMs)}`, `Total ${fmtMs(totalMs)}`)
                : tr("进行中", "In flight")}
            </Pill>
          </>
        }
      >
        <ResponseBlocks
          resp={inspected.response}
          stats={inspected.stream}
          raw={streamText}
          live={live}
        />
        {headers.response.length > 0 && (
          <Section
            title={tr("响应头", "Response headers")}
            count={tr(`${headers.response.length} 个`, `${headers.response.length}`)}
            defaultOpen={false}
          >
            <HeadersTable headers={headers.response} />
          </Section>
        )}
      </Direction>
    </div>
  );
}
