// 设置页共用：异步三态（加载 / 出错 / 空）的统一渲染。
//
// 每个页都写一遍「先判断 loading 再判断 error」的结果，是三个页三种写法、
// 错误样式各不相同。收成一个组件之后，出错时「重试」按钮也只有一个实现。

import type { ReactNode } from "react";
import { Button } from "../../components/ui/Button";
import { Banner, EmptyState, Loading } from "../../components/ui/Panel";
import { useT } from "../../lib/i18n";
import type { AsyncState } from "../../lib/useAsync";

export function AsyncBody<T>({
  state,
  empty,
  children,
}: {
  state: AsyncState<T>;
  empty: ReactNode;
  children: (data: T) => ReactNode;
}) {
  const t = useT();
  // 只有第一次（手里还没数据）才显示转圈；重拉期间留着旧数据，
  // 否则点一下「设为默认」整张列表就闪成转圈再弹回来。
  if (state.loading && state.data === null) return <Loading />;

  if (state.error) {
    return (
      <Banner
        kind="error"
        action={
          <Button size="sm" variant="secondary" onClick={state.reload}>
            {t("common.retry")}
          </Button>
        }
      >
        {state.error}
      </Banner>
    );
  }

  const data = state.data;
  if (data === null || (Array.isArray(data) && data.length === 0)) {
    return <EmptyState>{empty}</EmptyState>;
  }
  return <>{children(data)}</>;
}

/** 页面顶部的一句说明。设置项里有些事只能在文件里做，那些地方要把路径写出来。 */
export function PageIntro({ children }: { children: ReactNode }) {
  return <p className="mb-5 text-xs leading-relaxed text-dim">{children}</p>;
}

/**
 * 设置页的标题。单独一个组件是为了让「语言切换」只读一处 —— 每页各写一遍
 * `useT()` 再拼 key，迟早有一页忘了。
 */
export function PageTitle({
  id,
  fallback,
  className = "mb-4",
}: {
  id: string;
  fallback: string;
  className?: string;
}) {
  const tr = useT();
  return (
    <h1 className={`${className} text-[16px] font-semibold`}>
      {tr(`page.${id}`, undefined, fallback)}
    </h1>
  );
}
