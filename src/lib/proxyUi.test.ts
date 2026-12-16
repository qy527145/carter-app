import { describe, expect, test } from "bun:test";
import type { ProxyMode } from "./api";
import { effectiveProxyLabel, proxyBadge } from "./proxyUi";

// 「实际生效」这句话是代理设置里唯一的解释来源：两层合成错了，用户看到的
// 就是「明明填了地址却还是在直连」。这里按后端的 `proxy::resolve` 逐条对齐。

/** 测试用的翻译：直接返回 key，带上变量，断言时看得清走了哪一支。 */
const t = (key: string, vars?: Record<string, string | number>) =>
  vars ? `${key}:${Object.values(vars).join(",")}` : key;

const inherited = (mode: ProxyMode, url = "") => ({ mode, url });

describe("effectiveProxyLabel", () => {
  test("跟随默认时用的是上一层", () => {
    expect(
      effectiveProxyLabel(
        {
          mode: "inherit",
          url: "",
          inherited: inherited("custom", "127.0.0.1:7897"),
          systemProxy: null,
        },
        t,
      ),
    ).toBe("127.0.0.1:7897");
  });

  test("自己选的那一层压过默认", () => {
    expect(
      effectiveProxyLabel(
        {
          mode: "direct",
          url: "",
          inherited: inherited("custom", "127.0.0.1:7897"),
          systemProxy: null,
        },
        t,
      ),
    ).toBe("proxy.direct");
  });

  test("跟随系统时把检测到的地址写出来，没检测到就说直连", () => {
    expect(
      effectiveProxyLabel(
        {
          mode: "system",
          url: "",
          inherited: inherited("system"),
          systemProxy: "http://127.0.0.1:7890",
        },
        t,
      ),
    ).toBe("proxy.systemDetected:http://127.0.0.1:7890");
    expect(
      effectiveProxyLabel(
        { mode: "inherit", url: "", inherited: inherited("system"), systemProxy: null },
        t,
      ),
    ).toBe("proxy.systemNone");
  });

  test("选了指定却没填地址：按直连说", () => {
    expect(
      effectiveProxyLabel(
        { mode: "custom", url: "   ", inherited: inherited("direct"), systemProxy: null },
        t,
      ),
    ).toBe("proxy.direct");
  });
});

describe("proxyBadge", () => {
  test("跟随默认不占地方", () => {
    expect(proxyBadge("inherit", "", t)).toBeNull();
  });

  test("单独设过的才显示", () => {
    expect(proxyBadge("custom", "127.0.0.1:7897", t)).toBe("channels.proxyCustom:127.0.0.1:7897");
    expect(proxyBadge("system", "", t)).toBe("channels.proxySystem");
    expect(proxyBadge("direct", "", t)).toBe("channels.proxyDirect");
  });

  test("指定但没地址时不显示一个空标签", () => {
    expect(proxyBadge("custom", "  ", t)).toBeNull();
  });
});
