// 系统当前检测到的代理地址。
//
// 四处要它：网络页（默认代理与三个覆盖项）、渠道编辑弹窗、语音页、判定页。
// 逻辑一样 —— 打开时问一次后端，之后不再刷新（改系统设置后重开页面即可）。
// 写成 hook 是为了让「问一次」这件事只有一份，四个页面不会各写各的生命周期。

import { useEffect, useState } from "react";
import { systemProxy } from "./api";

export function useSystemProxy(): string | null {
  const [detected, setDetected] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    systemProxy()
      .then((p) => {
        if (alive) setDetected(p);
      })
      .catch(() => {
        // 探测失败不是错误：界面按「没检测到」处理，实际行为就是直连。
      });
    return () => {
      alive = false;
    };
  }, []);
  return detected;
}
