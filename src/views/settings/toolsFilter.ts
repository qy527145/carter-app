// 工具列表的搜索：左侧那点筛选逻辑单独放，好测也好复用。
//
// 为什么连说明一起搜：工具页上的名字是英文小写（`bash`、`carter_settings`），而用户
// 想到的往往是「记忆」「定时」「桌面上点一下」这种说法。只搜名字的话，这类词一个都
// 命中不了 —— 搜索框看着有，实际只能查到你已经知道名字的东西。
//
// 为什么把下划线换成空格：`carter_settings` 用「carter settings」搜不到，是这类搜索框
// 最容易被抱怨的一点。名字里多一份空格版本，两种写法都能命中。

/** 参与搜索的字段。`ToolRow` 结构上就满足它。 */
export type Searchable = {
  name: string;
  description: string;
  note: string | null;
};

/**
 * 按查询词筛工具。空查询原样返回全部。
 *
 * 多个词按 **AND** 处理（`bash 超时` 只留同时提到两者的），这样加词就能收窄；
 * 大小写不敏感。
 */
export function filterTools<T extends Searchable>(tools: readonly T[], query: string): T[] {
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (terms.length === 0) return [...tools];
  return tools.filter((tool) => {
    const hay = [
      tool.name,
      // 名字里的下划线当成词边界：`carter settings` 与 `carter_settings` 都命中。
      tool.name.replace(/_/g, " "),
      tool.description,
      tool.note ?? "",
    ]
      .join(" ")
      .toLowerCase();
    return terms.every((term) => hay.includes(term));
  });
}
