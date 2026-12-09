// 工单判定的引擎词条与端点拼接。
//
// 页面上要回答「现在是谁在判、它到底会打哪个地址」。这两件事都不该由组件各算一遍：
// 地址拼错时界面还写着「已连接」是最坏的一种谎。拼接规则与 core 的
// `assistant/decision.rs::Config::endpoint` 保持一致；摘要只读设置，不调接口。

import type { AppSettings, AssistantSettings, JudgeEngine, ModelRow } from "./api";
import { tr } from "./i18nContext";
import { displayName } from "./modelLabel";

/** Jev 的默认模型名，与 core 的 `decision::DEFAULT_MODEL` 一致。 */
export const DECISION_MODEL_DEFAULT = "decision-model-preview";

export const ENGINE_LABEL: Record<JudgeEngine, string> = {
  llm: tr("大语言模型", "LLM"),
  jev: tr("Jev 决策模型", "Jev decision model"),
};

/**
 * Jev 真正会 POST 的地址。
 *
 * 已经指向 `/decisions` 就原样用；填到 `/v1` 为止只补尾段；只给域名或网关前缀时
 * 补 `/v1/decisions`。空地址返回空串 —— 界面据此显示占位说明，而不是一个假地址。
 */
export function decisionEndpoint(base: string): string {
  const trimmed = base.trim().replace(/\/+$/, "");
  if (!trimmed) return "";
  if (trimmed.endsWith("/decisions")) return trimmed;
  if (trimmed.endsWith("/v1")) return `${trimmed}/decisions`;
  return `${trimmed}/v1/decisions`;
}

/** Jev 的地址填了没有。密钥可以不填（本地服务常见）。 */
export function jevConfigured(app: Pick<AppSettings, "decision_base_url">): boolean {
  return app.decision_base_url.trim() !== "";
}

/** 大语言模型那一侧此刻会用的模型：指针换成看得懂的称呼，具体模型走统一写法。 */
export function llmChoiceLabel(
  settings: Pick<AssistantSettings, "eval_model">,
  models: ModelRow[],
): string {
  const raw = settings.eval_model?.trim() ?? "";
  if (!raw) return tr("默认（副模型）", "Default (fast model)");
  if (raw === "@main") return tr("主模型", "Main model");
  if (raw === "@fast") return tr("副模型", "Fast model");
  return displayName(raw, models);
}

export type EngineState = {
  /** 选了它，但还缺配置。 */
  blocked: boolean;
  /** 一句话状态：用哪个模型、或缺什么。 */
  text: string;
};

/**
 * 引擎此刻的状态。`blocked` 不是错误 —— 选了 Jev 还没填地址时，判定会失败并记一笔
 * 「判断失败」，不会误接单；界面要在这之前说清楚。
 */
export function engineState(
  engine: JudgeEngine,
  settings: Pick<AssistantSettings, "eval_model">,
  app: Pick<AppSettings, "decision_base_url" | "decision_model">,
  models: ModelRow[],
): EngineState {
  if (engine === "llm") {
    return { blocked: false, text: llmChoiceLabel(settings, models) };
  }
  if (!jevConfigured(app)) {
    return { blocked: true, text: tr("还没填接口地址", "No endpoint set yet") };
  }
  return {
    blocked: false,
    text: app.decision_model.trim() || DECISION_MODEL_DEFAULT,
  };
}
