// 模型页的检索：一条模型能被哪些词搜到，查询词怎么切。
//
// 单独拎出来是因为它是这一页唯一有判断逻辑的地方 —— 剩下都是渲染。界面上一搜
// 就该出结果，所以匹配规则得能直接测：大小写、中文能力名、多个词同时命中。

import type { ModelRow } from "./api";
import { capabilityLabel } from "./format";

/**
 * 一条模型摊成的可搜文本。
 *
 * 收的是「用户可能记得住的任何一种写法」：引用（`ws/sonnet`）、渠道名、配置块名、
 * 实际发给上游的模型名、meta（`anthropic/claude-sonnet`）、目录里的展示名，以及
 * 能力名 —— 想找「支持图片的」时没人会记得住 `vision` 这个标记。
 */
export function modelHaystack(m: ModelRow): string {
  return [
    m.reference,
    m.provider,
    m.name,
    m.api_name,
    m.meta,
    m.label ?? "",
    ...m.capabilities,
    ...m.capabilities.map(capabilityLabel),
  ]
    .join(" ")
    .toLowerCase();
}

/**
 * 按查询词过滤。
 *
 * 空白切分后**每一段都要命中**（AND）：搜「claude 图片」要的是既叫 claude 又能
 * 看图的那些，而不是把只对上 claude 的也全留下 —— 那样等于没筛。空查询返回全部。
 */
export function matchModels(models: ModelRow[], query: string): ModelRow[] {
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (terms.length === 0) return models;
  return models.filter((m) => {
    const hay = modelHaystack(m);
    return terms.every((term) => hay.includes(term));
  });
}
