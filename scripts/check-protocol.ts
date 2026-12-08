// 跨语言协议对齐检查：`protocol.rs` 的结构体字段 ↔ `types.ts` 的类型字段。
//
// 这两份手写类型没有生成器，改一边忘另一边时**不会报错**：前端拿到一个少字段的
// 对象，读出来是 `undefined`，界面表现为「某个标签忽然空了」。这类问题在运行时
// 很难定位，所以在 `bun run check` 里加一道静态比对。
//
// 只比**两边都有**的类型里的字段名。类型系统本身（`string` / `number`、
// 联合类型）不做校验 —— 那份差异 rustc 与 tsc 各自会盯，重复一遍收益不大。
// 已知的合法差异写进 `ALLOW`：Rust 侧 `#[serde(skip)]` 的字段前端本来就不该有。

// 文件是模块：下面的顶层 `await` 只在模块里合法。
export {};

const RUST = "crates/carter-app-core/src/protocol.rs";
const TS = "src/lib/api/types.ts";

/** 双方都允许缺席的字段：`类型名 → 字段名 → 理由`。 */
const ALLOW: Record<string, Record<string, string>> = {
  // 例：`AssistantView` 里给界面用的派生字段在这里只由 TS 读，不参与比对。
};

function rustStructs(src: string): Map<string, string[]> {
  const out = new Map<string, string[]>();
  const re = /^pub struct (\w+)\s*\{([\s\S]*?)^\}/gm;
  for (const m of src.matchAll(re)) {
    const fields = [...m[2].matchAll(/^\s*pub (\w+):/gm)].map((x) => x[1]);
    out.set(m[1], fields);
  }
  return out;
}

function tsTypes(src: string): Map<string, string[]> {
  const out = new Map<string, string[]>();
  for (const m of src.matchAll(/^export type (\w+) = \{([\s\S]*?)^\};/gm)) {
    out.set(
      m[1],
      [...m[2].matchAll(/^\s*(\w+)\??:/gm)].map((x) => x[1]),
    );
  }
  for (const m of src.matchAll(/^export interface (\w+) \{([\s\S]*?)^\}/gm)) {
    out.set(
      m[1],
      [...m[2].matchAll(/^\s*(\w+)\??:/gm)].map((x) => x[1]),
    );
  }
  return out;
}

const rust = rustStructs(await Bun.file(RUST).text());
const ts = tsTypes(await Bun.file(TS).text());

let failed = false;
for (const [name, rustFields] of rust) {
  const tsFields = ts.get(name);
  if (!tsFields) continue; // 只在一边出现的类型不归这里管
  const allow = ALLOW[name] ?? {};
  const missingInTs = rustFields.filter((f) => !tsFields.includes(f) && !(f in allow));
  const missingInRust = tsFields.filter((f) => !rustFields.includes(f) && !(f in allow));
  if (missingInTs.length === 0 && missingInRust.length === 0) continue;
  failed = true;
  console.error(`✗ ${name}`);
  if (missingInTs.length) console.error(`  只在 Rust 侧：${missingInTs.join(", ")}`);
  if (missingInRust.length) console.error(`  只在 TS 侧：${missingInRust.join(", ")}`);
}

if (failed) {
  console.error(
    "\nprotocol.rs 与 types.ts 的字段对不上。改一边时两边同改；确属有意（如 serde skip），写进本脚本的 ALLOW。",
  );
  process.exit(1);
}
console.log(`协议字段一致（${[...rust.keys()].filter((k) => ts.has(k)).length} 个共有类型）`);
