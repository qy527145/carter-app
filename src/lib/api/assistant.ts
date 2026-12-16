import { invoke } from "@tauri-apps/api/core";

import { activeLocale, tr } from "../i18nContext";
import type { MessageView } from "./types";

// ---------------------------------------------------------------------------
// 常驻助理（镜像 `assistant/mod.rs`、`assistant/runtime.rs`）
// ---------------------------------------------------------------------------

export type AssistantMode = "observe" | "auto";

/** 值守层的工作方式：关 / 只写建议 / 授权内自决。 */
export type SuperviseMode = "off" | "observe" | "assist";
export type VerifyLevel = "recorded" | "rerun" | "off";

export type AssistantBudget = {
  max_turns: number;
  max_minutes: number;
  max_judgements: number;
};

export type SupervisorSettings = {
  mode: SuperviseMode;
  batch_ms: number;
  max_batch: number;
  daily_escalations: number;
  quiet_hours: [number, number] | null;
  verify: VerifyLevel;
  max_judgements: number;
  budget: AssistantBudget;
};

export type AssistantRule = {
  id: string;
  name: string;
  instruction: string;
  enabled: boolean;
};

/** 工单判定用哪个引擎：大语言模型，或 Jev 决策模型（`POST /v1/decisions`）。 */
export type JudgeEngine = "llm" | "jev";

export type AssistantSettings = {
  mode: AssistantMode;
  rules: AssistantRule[];
  scope: string;
  max_running: number;
  /**
   * 判定引擎。`llm` 用 `eval_model` 的回落链；`jev` 走应用设置里的
   * `decision_base_url` / `decision_model`，`eval_model` 不再生效。
   */
  judge_engine: JudgeEngine;
  eval_model: string | null;
  work_model: string | null;
  paused: boolean;
  supervisor: SupervisorSettings;
  /** 定期简报：多久汇报一次（分钟），0 = 不定期发。 */
  briefing: { every_minutes: number };
  /**
   * 主动推送：按档案（画像 / 偏好 / 纠正 / 手头的事）与近期工单自己找资讯，
   * 挑高度匹配的推给你。
   *
   * 默认关 —— 会主动打扰人的功能不该默认打开。**不需要订阅主题**：`topics`
   * 只是可选的额外关注，空着就完全按档案判断。
   */
  push: {
    enabled: boolean;
    every_minutes: number;
    daily_max: number;
    topics: string[];
  };
  /** 秘书的名字。默认「卡特」，用户可以改；界面上所有称呼都跟着它。 */
  name: string;
  /**
   * 每天给工单花的钱上限（USD）。`0` = 不限。
   *
   * 助理在你不在场时自己开工，唯一可能失控的就是花费。到线之后不再开新单，
   * 已经在跑的照常收尾。
   */
  daily_cost_usd: number;
};

/**
 * 秘书的默认名字，与 core 的 `assistant::DEFAULT_NAME` 一致。
 *
 * 只有中文名叫「卡特」—— 英文界面里叫「Carter」。用户改过名字就按改过的来，
 * 这只是没改过时的回退（见 `lib/secretaryName.ts`）。
 */
export function defaultSecretaryName(): string {
  return activeLocale() === "en" ? "Carter" : "卡特";
}

/** 秘书工作流里的一条。与 `assistant/feed.rs` 一一对应。 */
export type FeedKind =
  | "brief"
  | "intake"
  | "dispatch"
  | "report"
  | "letter"
  | "verify"
  | "directive"
  | "proposal"
  | "escalation"
  | "answer"
  | "close"
  | "action"
  | "alert"
  | "briefing"
  | "push";

export type FeedActor = "boss" | "secretary" | "worker" | "system";

export type FeedItem = {
  id: string;
  at: number;
  kind: FeedKind;
  actor: FeedActor;
  title: string;
  body?: string;
  ticket?: string | null;
  ticket_label?: string;
  escalation?: string | null;
  tone?: "" | "ok" | "warn" | "error";
};

export type AssistantSourceState = {
  baselined: boolean;
  next_at: number;
  last_polled_at: number | null;
  last_new: number;
  last_error: string | null;
  failures: number;
};

export type AssistantSource = {
  id: string;
  name: string;
  command: string;
  cwd: string;
  every_minutes: number;
  /**
   * 触发命令：一条长驻命令，它每吐一行就让这个来源立刻查一次。空 = 只按定时检查。
   * 它不产生事件 —— 查的仍是 `command`，格式与去重都照旧。
   */
  trigger: string;
  enabled: boolean;
  state: AssistantSourceState;
};

/** 触发命令的运行状态。面板上用它说明监听器还活着，还是已经退了几次。 */
export type AssistantTriggerStatus = {
  /** 重启过几次（不含第一次拉起）。 */
  restarts: number;
  /** 最近吐出来的一行 —— 有更新就说明监听器活着。 */
  last_line: string | null;
  last_line_at: number | null;
  /** 最近一次退出 / 拉不起来的原因。正常时是 null。 */
  last_error: string | null;
};

export type Verdict = "accept" | "would_accept" | "attach" | "duplicate" | "ignore" | "unavailable";

export type AssistantDecision = {
  id: string;
  at: number;
  source_id: string;
  source_name: string;
  events: string[];
  verdict: Verdict;
  rule: string | null;
  reason: string;
  title: string | null;
  task: string | null;
  ticket_id: string | null;
  dismissed: boolean;
};

export type TicketStatus =
  | "queued"
  | "working"
  | "verifying"
  | "rework"
  | "ready"
  | "blocked"
  | "failed"
  | "needs_decision"
  | "needs_user"
  | "unreported"
  | "waiting"
  | "dropped"
  | "done"
  | "stopped";

export type AssistantTicket = {
  id: string;
  number: number;
  title: string;
  /** 交给执行会话的原始任务书（含规则正文与事件原文）。**不给老板看**，只在详情里折起来。 */
  task: string;
  /** 这件事为什么会存在的一句话。没有就从事件原文里还原。 */
  why?: string;
  rule: string;
  source_id: string;
  source_name: string;
  cwd: string;
  events: string[];
  created_at: number;
  updated_at: number;
  /** 上次被叫停后重新唤醒的时刻。预算的「分钟」从这里算起。旧工单没有。 */
  resumed_at?: number;
  status: TicketStatus;
  session_id: string | null;
  summary: string | null;
  question: string | null;
  /** `question` 的候选答案。没有就不给。 */
  options?: string[];
  pending: string[];
  runs: number;
  /** 助理对话里这条的汇报被划掉了（「忽略」）。面板上照常显示。 */
  ignored?: boolean;
  /** `waiting` 时在等什么。唤醒后就没有了。 */
  wait?: AssistantWait;
  /** 子工单从父单继承到的更窄范围；空 = 不额外收窄。 */
  narrowed?: ActionClass[];
  /** 验收标准。 */
  acceptance?: string[];
  budget?: AssistantBudget;
  used?: { turns: number; minutes: number; judgements: number };
  judgement?: {
    rounds: number;
    last_at: number;
    last_topic: string | null;
    escalation: string | null;
  };
  evidence?: AssistantEvidence | null;
  /** 已发出、尚未被汇报回应的值守指令。 */
  open_directive?: string | null;
  /** 派单时额外授予的能力。`config` = 这张工单可以建 / 改观察源与接单规则。 */
  grants?: AssistantTicketGrant[];
};

export type AssistantTicketGrant = "config";

export type AssistantEvidence = {
  checks: {
    cmd: string;
    ok: boolean;
    exit: number | null;
    tail: string;
    at: number;
  }[];
  changes: string[];
  diff_hash?: string | null;
  note: string;
  verified: boolean;
};

/** 可授予 / 可请示的动作类别。与 `assistant/charter.rs` 一一对应。 */
export type ActionClass =
  | "edit_code"
  | "run_checks"
  | "retry"
  | "adjust_plan"
  | "inspect"
  | "add_dependency"
  | "change_public_api"
  | "config_write"
  | "push"
  | "open_pr"
  | "comment_external"
  | "send_message"
  | "delete_files"
  | "spend_money";

/** 动作类 → 界面称呼。取一次放在常量里，切换语言后重新载入即跟着变。 */
export const ACTION_CLASS_LABEL: Record<ActionClass, string> = {
  edit_code: tr("改代码", "Edit code"),
  run_checks: tr("跑检查", "Run checks"),
  retry: tr("重试", "Retry"),
  adjust_plan: tr("调整方案", "Adjust plan"),
  inspect: tr("查看", "Inspect"),
  add_dependency: tr("加依赖", "Add dependency"),
  change_public_api: tr("改公共接口", "Change public API"),
  config_write: tr("改配置", "Write config"),
  push: tr("推送", "Push"),
  open_pr: tr("开 PR", "Open PR"),
  comment_external: tr("对外评论", "Comment externally"),
  send_message: tr("对外发消息", "Send external message"),
  delete_files: tr("删除文件", "Delete files"),
  spend_money: tr("花钱", "Spend money"),
};

/**
 * 不可逆动作：默认每次都请示；可以在授权表的项目例外里放开，但要带条件或次数上限
 * （与 core 的 `charter::Risk::Irreversible` 一一对应）。
 */
export const IRREVERSIBLE_ACTIONS: ActionClass[] = [
  "push",
  "open_pr",
  "comment_external",
  "send_message",
  "delete_files",
  "spend_money",
];

export type CharterScope =
  | { kind: "global" }
  | { kind: "project"; value: string }
  | { kind: "source"; value: string };

/** 一个动作在授权表里的裁决：允许 / 问我 / 禁止。 */
export type PolicyVerdict = "allow" | "ask" | "deny";

/** 放开一个动作时附带的条件。空列表 / null = 不限。 */
export type PolicyConditions = {
  /** 用户明确选择「不限条件」，不再按分支/对象/路径/金额拦截。 */
  unrestricted: boolean;
  push_branches: string[];
  message_targets: string[];
  delete_paths: string[];
  spend_per_action: number | null;
};

/** 频率配额：超过就回到请示。null = 不限。 */
export type PolicyQuota = {
  per_hour: number | null;
  per_day: number | null;
};

/** 一个项目 / 来源的例外，只存与基线不同的格子。 */
export type PolicyRule = {
  id: string;
  scope: CharterScope;
  label: string;
  overrides: Partial<Record<ActionClass, PolicyVerdict>>;
  conditions: PolicyConditions;
  quota: PolicyQuota;
  checks: string[];
  note: string;
};

/** 临时窗口：到点自动收回。 */
export type PolicyWindow = {
  id: string;
  scope: CharterScope;
  actions: ActionClass[];
  until: number;
  created_at: number;
  note: string;
};

/** 授权表：出厂基线 + 例外 + 临时窗口。 */
export type Policy = {
  baseline: Record<ActionClass, PolicyVerdict>;
  rules: PolicyRule[];
  windows: PolicyWindow[];
};

export type EscalationChoice = {
  id: string;
  label: string;
  consequence: string;
  risky: boolean;
};

export type Escalation = {
  id: string;
  ticket: string | null;
  ticket_label: string;
  created_at: number;
  expires_at: number;
  on_expiry: "hold" | "execute_default";
  brief: {
    situation: string;
    proposal: string;
    options: EscalationChoice[];
    if_silent: string;
    refs: string[];
  };
  status: "open" | "answered" | "expired" | "withdrawn" | "superseded";
  answer?: {
    choice?: string;
    text?: string;
    at: number;
  } | null;
  topic: string;
};

export type LedgerEntry = {
  id: string;
  at: number;
  kind:
    | "report"
    | "verify"
    | "directive"
    | "escalation"
    | "answer"
    | "action"
    | "outcome"
    | "interrupt";
  actor: "worker" | "supervisor" | "user" | "system";
  ticket?: string;
  session?: string;
  in_reply_to?: string;
  auth?: unknown;
  data: unknown;
};

export type AssistantMetrics = {
  day: string;
  escalations_today: number;
  answered_today: number;
  expired_today: number;
  directives_today: number;
  proposed_today: number;
  verify_fail_today: number;
  open_escalations: number;
  open_tickets: number;
  self_resolved: number | null;
};

/** 用户交代的长期事项：工单会结束，这些不会自己结束。 */
export type AssistantObligation = {
  id: string;
  text: string;
  kind: "standing" | "one_shot" | "rule" | "preference";
  state: "active" | "paused" | "done" | "abandoned";
  created_at: number;
  updated_at: number;
  review_at?: number | null;
  tickets: string[];
};

/**
 * 一张「等回复」的工单在等什么：盯哪个观察源、新行里含哪些关键词算等到、最晚等到几点。
 * 等到了运行时直接把那几行送回工单，不经评估。
 */
export type AssistantWait = {
  source_id: string;
  keywords: string[];
  until: number;
  note: string;
  /** 探测命令：观察源看不到对方后续时，工单自己给的那条命令，运行时每 30 秒替它跑。 */
  probe?: string;
  /** 探测命令的运行状态；只关心上次有没有失败。 */
  probe_state?: { last_error: string | null; failures: number; last_polled_at: number | null };
};

/**
 * 这条记忆由谁遵守。
 *
 * `worker` 的会随工单任务书一起发进执行会话 —— 工单读不到这条对话，只有它带得过去。
 * 用户说「回复钉钉要通俗点」属于这一类。
 */
export type AssistantAudience = "assistant" | "worker";

/** 这条记忆记的是哪一类事。与后端 `memory::Kind` 一一对应。 */
export type AssistantMemoryKind = "prefer" | "pitfall" | "fact";

export type AssistantMemory = {
  id: string;
  text: string;
  source: string;
  /** 缺省是 `prefer`（老数据反序列化出来的都按它）。 */
  kind?: AssistantMemoryKind;
  /** 缺省是 `assistant`（老数据反序列化出来的都按它）。 */
  audience?: AssistantAudience;
  /** 项目记忆带这个（目录）；全局记忆没有。 */
  project?: string | null;
  /** 置信度 0–100。推断出来的会低于 100。 */
  confidence?: number;
  created_at: number;
  updated_at: number;
};

export type AssistantEpisode = {
  number: number;
  started_at: number;
  ended_at: number;
  summary: string;
  turns: number;
};

export type AssistantView = {
  settings: AssistantSettings;
  memories: AssistantMemory[];
  episodes: AssistantEpisode[];
  sources: AssistantSource[];
  /** 新的在前。 */
  decisions: AssistantDecision[];
  tickets: AssistantTicket[];
  /** 新的在前。 */
  escalations?: Escalation[];
  /** 授权表：出厂基线 + 项目例外 + 临时窗口。 */
  policy?: Policy;
  next_number: number;
  /** 正在检查的观察源 id。 */
  busy: string[];
  /** 要人处理的件数。 */
  attention: number;
  /** 各来源触发命令的运行状态（来源 id → 状态）。没配触发命令的不在这里。 */
  triggers?: Record<string, AssistantTriggerStatus>;
  /** 有工单在等回复、正在加密轮询的来源 id。 */
  urgent_sources?: string[];
  /** 每张工单最近一条汇报在助理对话里的轮次号（工单 id → 轮）。卡片上的「去对话」用它。 */
  report_turns?: Record<string, number>;
  /** 值守指标。 */
  metrics?: AssistantMetrics;
  /** 用户交代的长期事项。 */
  obligations?: AssistantObligation[];
};

export type TicketAction =
  | { type: "reply"; text: string }
  | { type: "retry" }
  | { type: "done" }
  | { type: "stop" }
  /** 助理对话里那条汇报划掉：不回答、也不结束，只是别再排在「等你回复」里。 */
  | { type: "ignore" };

export function getAssistant(): Promise<AssistantView> {
  return invoke<AssistantView>("get_assistant");
}

/** 改长期记忆：`text` 为空 = 删掉，`id` 为空 = 新增。 */
export function saveAssistantMemory(
  id: string | null,
  text: string,
  audience?: AssistantAudience,
  kind?: AssistantMemoryKind,
): Promise<void> {
  return invoke<void>("save_assistant_memory", {
    id,
    text,
    audience: audience ?? null,
    kind: kind ?? null,
  });
}

export function getAssistantEpisode(number: number): Promise<MessageView[]> {
  return invoke<MessageView[]>("get_assistant_episode", { number });
}

/**
 * 助理对话立刻开新一期：之前的原话进往期存档、整理出纪要与记忆，之后不再进上下文。
 * 正在说话时排队，这一轮跑完再切；完成时会话发 `assistant_episode`。
 */
export function newAssistantEpisode(): Promise<void> {
  return invoke<void>("new_assistant_episode");
}

export function saveAssistantSettings(settings: AssistantSettings): Promise<void> {
  return invoke<void>("save_assistant_settings", { settings });
}

/** 测一段**还没保存**的 Jev 判定配置。失败也带回实际打到的地址与延迟。 */
export type DecisionTestOutcome = {
  endpoint: string;
  model: string;
  latency_ms: number;
  ok: boolean;
  decision: string;
  reason: string;
  error: string | null;
};

export function testDecisionModel(
  baseUrl: string,
  model: string,
  apiKey: string,
  /** 输入框里还没保存的代理：测试用它，而不是已保存的那份。 */
  draft?: { mode?: string; url?: string },
): Promise<DecisionTestOutcome> {
  return invoke<DecisionTestOutcome>("test_decision_model", { baseUrl, model, apiKey, draft });
}

export function saveAssistantSource(source: AssistantSource): Promise<void> {
  return invoke<void>("save_assistant_source", { source });
}

export function deleteAssistantSource(id: string): Promise<void> {
  return invoke<void>("delete_assistant_source", { id });
}

/** 现在就检查一次。返回新行数（第一次只建基线，是 0）。 */
export function pollAssistantSource(id: string): Promise<number> {
  return invoke<number>("poll_assistant_source", { id });
}

/** 试跑命令，返回原样输出。 */
export function testAssistantCommand(command: string, cwd: string): Promise<string> {
  return invoke<string>("test_assistant_command", { command, cwd });
}

export function assistantTicketAction(ticketId: string, action: TicketAction): Promise<void> {
  return invoke<void>("assistant_ticket_action", { ticketId, action });
}

/** 拍板一条请示。`choice` 是选项 id；也可以只给一句自由回答。 */
export function answerAssistantEscalation(
  id: string,
  choice: string | null,
  text: string | null,
): Promise<void> {
  return invoke<void>("answer_assistant_escalation", { id, choice, text });
}

/** 保存整张授权表。界面按列编辑后一次性提交。 */
export function saveAssistantPolicy(policy: Policy): Promise<Policy> {
  return invoke<Policy>("save_assistant_policy", { policy });
}

/** 开一个临时窗口：一段时间内放开几个动作，到点自动收回。 */
export function addAssistantWindow(
  window: Omit<PolicyWindow, "id" | "created_at"> & { id?: string; created_at?: number },
): Promise<PolicyWindow> {
  return invoke<PolicyWindow>("add_assistant_window", { window });
}

/** 提前收回一个临时窗口。 */
export function closeAssistantWindow(id: string): Promise<void> {
  return invoke<void>("close_assistant_window", { id });
}

/** 秘书工作流。`before` 给了就取那之前的（往上翻页）；`ticket` 只看那一张。 */
export function getAssistantFeed(opts?: {
  limit?: number;
  before?: number;
  ticket?: string;
}): Promise<FeedItem[]> {
  return invoke<FeedItem[]>("get_assistant_feed", {
    limit: opts?.limit ?? null,
    before: opts?.before ?? null,
    ticket: opts?.ticket ?? null,
  });
}

/** 让秘书现在就汇报一次。返回是否真的发了。 */
export function sendAssistantBriefing(): Promise<boolean> {
  return invoke<boolean>("send_assistant_briefing");
}

/**
 * 让秘书现在就找一条推给你。
 *
 * 只踢起那一轮检索：推出什么会以一条消息出现在助理对话里；没有值得推的就什么都不发。
 * 跳过间隔判断，但**不**跳过总开关与每日上限 —— 关着就是关着。
 */
export function pushAssistantNow(): Promise<void> {
  return invoke<void>("push_assistant_now");
}

/** 决策台账。`ticket` 给了就只看那一张。 */
export function getAssistantLedger(ticket?: string | null, limit?: number): Promise<LedgerEntry[]> {
  return invoke<LedgerEntry[]>("get_assistant_ledger", {
    ticket: ticket ?? null,
    limit: limit ?? null,
  });
}

export function approveAssistantDecision(decisionId: string): Promise<string> {
  return invoke<string>("approve_assistant_decision", { decisionId });
}

export function dismissAssistantDecision(decisionId: string): Promise<void> {
  return invoke<void>("dismiss_assistant_decision", { decisionId });
}

export function reassessAssistantDecision(decisionId: string): Promise<AssistantDecision> {
  return invoke<AssistantDecision>("reassess_assistant_decision", { decisionId });
}

export function setDefaultModel(modelRef: string): Promise<void> {
  return invoke<void>("set_default_model", { modelRef });
}

/** models.dev 目录里的一个模型。镜像 `catalog.rs` 的 `CatalogEntry`。 */
export type CatalogEntry = {
  /** models.dev 的模型 id —— `meta` 的后半截，也是官方端点认的模型名。 */
  id: string;
  name: string;
  context_window: number | null;
  max_output_tokens: number | null;
  reasoning: boolean;
  /** 能力标记，与 `ModelRow.capabilities` 同一套字符串。 */
  capabilities: string[];
  /** 同一系列的名字（`claude-opus` / `deepseek-v4`）。目录对话框按它分组。 */
  family: string | null;
  deprecated: boolean;
  release_date: string | null;
};

/** 某个 models.dev 服务商下的模型，能用的、新的在前。还没有缓存时会 reject。 */
export function listCatalogModels(providerId: string): Promise<CatalogEntry[]> {
  return invoke<CatalogEntry[]>("list_catalog_models", { providerId });
}

/**
 * 一次刷新的结果。镜像 `catalog::RefreshOutcome`。
 *
 * `source === "builtin"` 表示所有源都没拉到，用的是编进安装包的快照 —— 界面要
 * 明说这一点，别让用户以为刷新成功了。
 */
export type RefreshOutcome = {
  count: number;
  source: string;
  failed: { source: string; error: string }[];
  fetched_at: number;
};

/** 拉一次 models.dev 目录（按官方 → 镜像 → 用户填的源的顺序试）。 */
export function refreshModelCatalog(): Promise<RefreshOutcome> {
  return invoke<RefreshOutcome>("refresh_model_catalog");
}
