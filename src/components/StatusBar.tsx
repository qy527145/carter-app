// 底部状态栏：本次对话**累计**的用量（缓存分读写单列）与总成本。
//
// 口径是整条对话，不是最近一轮：切走再切回来接着累计（后端按会话落了一份账，
// 见 core 的 `usage.rs`；事件只负责往上加）。
//
// 模型与工作目录**不在这里** —— 它们已经挪到输入框下方。同一个东西出现在两处时，
// 用户不知道该看哪个、也不知道哪一处能点（输入框下面那个还能点开切换）。
//
// 缓存读写刻意与普通输入并列显示 —— prompt cache 命中是这个客户端要让人一眼看到
// 的指标（命中与否直接决定成本），藏进 tooltip 就失去意义了。

import { useStore } from "../store";

function Stat({ label, value }: { label: string; value: number }) {
  return (
    <span className="inline-flex items-baseline gap-1 whitespace-nowrap">
      <span className="text-dim">{label}</span>
      <span className="tabular-nums text-ink">{value.toLocaleString()}</span>
    </span>
  );
}

export function StatusBar() {
  const usage = useStore((s) => s.usage);
  const cost = useStore((s) => s.cost);

  return (
    <div className="flex h-7 shrink-0 items-center gap-3 overflow-hidden border-t border-edge bg-card px-4 text-[11px]">
      {usage ? (
        <span
          className="flex shrink-0 items-center gap-3"
          title="本次对话累计用量（跨轮求和，切走再回来接着算）"
        >
          <Stat label="总输入" value={usage.input_tokens} />
          <Stat label="总输出" value={usage.output_tokens} />
          {usage.thinking_tokens > 0 && <Stat label="思考" value={usage.thinking_tokens} />}
          {/* 缓存读写分开单列，读命中用 tone 色点出来 —— 这是最该被看见的一项。 */}
          <span className="inline-flex items-baseline gap-1 whitespace-nowrap">
            <span className="text-dim">总缓存读</span>
            <span className="tabular-nums text-tone-green">
              {usage.cache_read_tokens.toLocaleString()}
            </span>
          </span>
          <span className="inline-flex items-baseline gap-1 whitespace-nowrap">
            <span className="text-dim">总缓存写</span>
            <span className="tabular-nums text-dim">
              {usage.cache_write_tokens.toLocaleString()}
            </span>
          </span>
        </span>
      ) : (
        <span className="shrink-0 text-dim">暂无用量</span>
      )}

      <span className="shrink-0 tabular-nums text-ink" title="本次对话累计成本（USD）">
        总计费 ${cost.toFixed(4)}
      </span>
    </div>
  );
}
