//! 授权表：值守层能自己决定什么、什么必须请示人。
//!
//! ## 为什么是代码，不是提示词
//!
//! 「可以自己拍板」如果只写在提示词里，模型随时可以合理地认为某件事在授权内。
//! 所以授权在这里是**可枚举的动作类别 + 三态裁决**，由 `supervise_judge` 在写入
//! 之前逐条校验；子工单的授权用 [`Policy::narrow`] 收窄。
//!
//! ## 一张基线表，不是一叠合同
//!
//! 旧模型是「一份份授权书」，每份自带期限，于是用户要不停地续期。这里换成：
//!
//! * **基线**：出厂默认。仓库内的动作允许自决，对外/不可逆的一律先问。
//! * **例外**：按项目或来源只覆盖**与基线不同的格子**。项目例外不会盖掉全局，
//!   没写的格子继续用基线。
//! * **窗口**：可选的临时放手（今晚、48 小时），到期自动收回，不产生续期负担。
//!
//! ## 不可逆动作靠条件与配额，不靠倒计时
//!
//! 「推送到 main」和「给客户群发消息」的风险不随租约变老而降低；时间箱只是把
//! 确认往后推。真正该绑定的是**对象与次数**：只推这些分支、只发这些群、删这些
//! 路径、单次花多少钱、每小时最多几次。条件对不上或配额用完就回到请示。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::protocol::now_ms;

/// 一类可授予/可请示的动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionClass {
    /// 改代码、写文件（仓库内）。
    EditCode,
    /// 跑测试、lint、构建。
    RunChecks,
    /// 重试上一次失败的操作。
    Retry,
    /// 调整实现方案、任务范围（不改变目标）。
    AdjustPlan,
    /// 只读查看：读文件、跑只读命令、看 diff。
    Inspect,
    /// 加依赖。
    AddDependency,
    /// 改公共接口（跨模块契约）。
    ChangePublicApi,
    /// 改配置（项目配置、应用设置）。
    ConfigWrite,
    /// 推送。
    Push,
    /// 开 PR。
    OpenPr,
    /// 对外评论（PR、issue）。
    CommentExternal,
    /// 对外发消息（钉钉、邮件等）。
    SendMessage,
    /// 删除文件或数据。
    DeleteFiles,
    /// 花钱（购买、下单、付费 API）。
    SpendMoney,
}

/// 风险等级。基线只允许 [`Risk::Low`] 与 [`Risk::Reversible`] 自决。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Low,
    Reversible,
    Costly,
    Irreversible,
}

/// 一个动作在表里的裁决。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// 可以自己做。
    Allow,
    /// 每次请示。
    Ask,
    /// 一律不做（连请示都不问，直接拒绝）。
    Deny,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Self::Allow => "允许",
            Self::Ask => "问我",
            Self::Deny => "禁止",
        }
    }

    /// 界面上的循环顺序：允许 → 问我 → 禁止（再点一下回到「跟随默认」）。
    pub fn next(self) -> Self {
        match self {
            Self::Allow => Self::Ask,
            Self::Ask => Self::Deny,
            Self::Deny => Self::Allow,
        }
    }
}

impl ActionClass {
    pub const ALL: [ActionClass; 14] = [
        Self::EditCode,
        Self::RunChecks,
        Self::Retry,
        Self::AdjustPlan,
        Self::Inspect,
        Self::AddDependency,
        Self::ChangePublicApi,
        Self::ConfigWrite,
        Self::Push,
        Self::OpenPr,
        Self::CommentExternal,
        Self::SendMessage,
        Self::DeleteFiles,
        Self::SpendMoney,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::EditCode => "edit_code",
            Self::RunChecks => "run_checks",
            Self::Retry => "retry",
            Self::AdjustPlan => "adjust_plan",
            Self::Inspect => "inspect",
            Self::AddDependency => "add_dependency",
            Self::ChangePublicApi => "change_public_api",
            Self::ConfigWrite => "config_write",
            Self::Push => "push",
            Self::OpenPr => "open_pr",
            Self::CommentExternal => "comment_external",
            Self::SendMessage => "send_message",
            Self::DeleteFiles => "delete_files",
            Self::SpendMoney => "spend_money",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::EditCode => "改代码",
            Self::RunChecks => "跑检查",
            Self::Retry => "重试",
            Self::AdjustPlan => "调整方案",
            Self::Inspect => "查看",
            Self::AddDependency => "加依赖",
            Self::ChangePublicApi => "改公共接口",
            Self::ConfigWrite => "改配置",
            Self::Push => "推送",
            Self::OpenPr => "开 PR",
            Self::CommentExternal => "对外评论",
            Self::SendMessage => "对外发消息",
            Self::DeleteFiles => "删除文件",
            Self::SpendMoney => "花钱",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        Self::ALL
            .into_iter()
            .find(|a| a.id() == s || a.label() == s)
    }

    /// 风险分类。这张表是本模块的核心，改它等于改产品底线。
    pub fn risk(self) -> Risk {
        match self {
            Self::Inspect | Self::RunChecks => Risk::Low,
            // 仓库内、可回滚。
            Self::EditCode | Self::Retry | Self::AdjustPlan => Risk::Reversible,
            // 可逆，但有成本：多一个依赖、多一处契约、多一次配置改动。
            Self::AddDependency | Self::ChangePublicApi | Self::ConfigWrite => Risk::Costly,
            // 出仓库了：发出去就收不回，或者根本不可逆。
            Self::Push
            | Self::OpenPr
            | Self::CommentExternal
            | Self::SendMessage
            | Self::DeleteFiles
            | Self::SpendMoney => Risk::Irreversible,
        }
    }

    /// 出厂基线：仓库内的事自己做，出仓库和不可逆的一律先问。
    pub fn baseline_verdict(self) -> Verdict {
        match self.risk() {
            Risk::Low | Risk::Reversible => Verdict::Allow,
            Risk::Costly | Risk::Irreversible => Verdict::Ask,
        }
    }

    /// 能不能靠「基线」授予。不可逆动作永远不能 —— 只能写进例外或窗口。
    pub fn baseline_grantable(self) -> bool {
        self.baseline_verdict() == Verdict::Allow
    }
}

/// 授权表管到哪儿。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum Scope {
    /// 全局：覆盖所有项目，也是「默认」那一列。
    #[default]
    Global,
    /// 某个项目目录（绝对路径）。
    Project(String),
    /// 某个观察源开出来的工单。
    Source(String),
}

impl Scope {
    pub fn label(&self) -> String {
        match self {
            Self::Global => "所有项目".into(),
            Self::Project(p) => p.clone(),
            Self::Source(s) => format!("来源 {s}"),
        }
    }

    pub fn applies(&self, cwd: &str, source_id: &str) -> bool {
        match self {
            Self::Global => true,
            Self::Project(p) => p == cwd,
            Self::Source(s) => s == source_id,
        }
    }

    /// 越具体的范围优先：来源 > 项目 > 全局。
    pub fn specificity(&self) -> u8 {
        match self {
            Self::Global => 0,
            Self::Project(_) => 1,
            Self::Source(_) => 2,
        }
    }

    pub fn same_place(&self, other: &Scope) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other) && self == other
    }
}

/// 授予「允许」时附加的条件。空 = 不限条件。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conditions {
    /// 明确选择「不限制条件」。勾上之后不再按分支 / 对象 / 路径 / 金额拦截；
    /// 这是用户亲手做的决定，不是「忘了填」。
    pub unrestricted: bool,
    /// 推送只允许这些分支；空 = 不限。
    pub push_branches: Vec<String>,
    /// 对外发消息只允许这些对象（群 / 人 / 频道）；空 = 不限。
    pub message_targets: Vec<String>,
    /// 删除只允许这些路径前缀；空 = 不限。
    pub delete_paths: Vec<String>,
    /// 单次花钱上限（美元）。
    pub spend_per_action: Option<f64>,
}

impl Conditions {
    pub fn is_empty(&self) -> bool {
        !self.unrestricted
            && self.push_branches.is_empty()
            && self.message_targets.is_empty()
            && self.delete_paths.is_empty()
            && self.spend_per_action.is_none()
    }

    /// 用指令原文核对条件。不满足返回原因，调用方据此降级成请示。
    pub fn check(&self, action: ActionClass, detail: &str) -> Result<(), String> {
        if self.unrestricted {
            return Ok(());
        }
        match action {
            ActionClass::Push if !self.push_branches.is_empty() => {
                let Some(branch) = push_branch(detail) else {
                    return Err("看不出要推哪个分支".into());
                };
                let ok = self
                    .push_branches
                    .iter()
                    .any(|b| branch_matches(b, &branch));
                if !ok {
                    return Err(format!("分支 `{branch}` 不在允许列表里"));
                }
            }
            ActionClass::SendMessage if !self.message_targets.is_empty() => {
                let d = detail.to_lowercase();
                let ok = self
                    .message_targets
                    .iter()
                    .any(|t| !t.trim().is_empty() && d.contains(&t.to_lowercase()));
                if !ok {
                    return Err("发消息的对象不在允许列表里".into());
                }
            }
            ActionClass::DeleteFiles if !self.delete_paths.is_empty() => {
                let ok = self
                    .delete_paths
                    .iter()
                    .any(|p| !p.trim().is_empty() && detail.contains(p.trim()));
                if !ok {
                    return Err("要删的路径不在允许列表里".into());
                }
            }
            ActionClass::SpendMoney => {
                let amount = spend_amount(detail);
                if let Some(limit) = self.spend_per_action {
                    match amount {
                        Some(a) if a <= limit => {}
                        Some(a) => return Err(format!("这次要花 {a:.2}，超过单次上限 {limit:.2}")),
                        None => return Err("看不出这次要花多少钱".into()),
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// 从 `git push` 的参数里取分支名。取不到就是 `None` —— 条件判断会因此降级成请示。
fn push_branch(detail: &str) -> Option<String> {
    for seg in detail.split(['\n', ';', '&', '|']) {
        let words: Vec<&str> = seg.split_whitespace().collect();
        let Some(i) = words.iter().position(|w| *w == "push") else {
            continue;
        };
        // 跳过选项与远端，最后一个非选项参数就是分支（`origin main` / `-u origin feat/x`）。
        let rest: Vec<&str> = words[i + 1..]
            .iter()
            .copied()
            .filter(|w| !w.starts_with('-'))
            .collect();
        if let Some(last) = rest.last() {
            let branch = last.split(':').next().unwrap_or(last);
            let branch = branch.trim_matches(['"', '\'']);
            if !branch.is_empty() && branch != "origin" && branch != "upstream" {
                return Some(branch.to_string());
            }
        }
    }
    None
}

/// 支持 `main`、`release/*` 这种前缀通配。
fn branch_matches(pattern: &str, branch: &str) -> bool {
    let p = pattern.trim();
    if p.is_empty() {
        return false;
    }
    match p.strip_suffix('*') {
        Some(prefix) => branch.starts_with(prefix),
        None => p == branch,
    }
}

/// 从指令原文里尽力取一个金额（`$12.5` / `12.5 USD` / `花 12.5 元`）。
fn spend_amount(detail: &str) -> Option<f64> {
    let mut num = String::new();
    for c in detail.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
        } else if !num.is_empty() {
            break;
        }
    }
    num.parse().ok()
}

/// 频率配额：超过就回到请示。比时间箱更能拦住跑飞的循环。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Quota {
    /// 每小时最多自动执行几次。
    pub per_hour: Option<u32>,
    /// 每天最多自动执行几次。
    pub per_day: Option<u32>,
}

impl Quota {
    pub fn is_empty(&self) -> bool {
        self.per_hour.is_none() && self.per_day.is_none()
    }

    pub fn check(&self, usage: Usage) -> Result<(), String> {
        if let Some(max) = self.per_hour
            && usage.hour >= max
        {
            return Err(format!("这个小时已经自动执行 {max} 次了"));
        }
        if let Some(max) = self.per_day
            && usage.day >= max
        {
            return Err(format!("今天已经自动执行 {max} 次了"));
        }
        Ok(())
    }
}

/// 最近一小时内 / 一天内已经自动执行过几次（从台账算）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub hour: u32,
    pub day: u32,
}

/// 一个作用域的例外。只存与基线不同的格子。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub scope: Scope,
    /// 界面上显示的名字；空就用 scope 的路径。
    #[serde(default)]
    pub label: String,
    /// 与基线不同的格子。
    #[serde(default)]
    pub overrides: BTreeMap<ActionClass, Verdict>,
    #[serde(default)]
    pub conditions: Conditions,
    #[serde(default)]
    pub quota: Quota,
    /// 验证命令：汇报 `ready` 时可以重跑它们来核对。
    #[serde(default)]
    pub checks: Vec<String>,
    #[serde(default)]
    pub note: String,
}

impl Rule {
    pub fn new(scope: Scope) -> Self {
        let label = match &scope {
            Scope::Global => "默认".into(),
            Scope::Project(p) => p.clone(),
            Scope::Source(s) => format!("来源 {s}"),
        };
        Self {
            id: format!("rule_{}", now_ms()),
            scope,
            label,
            overrides: BTreeMap::new(),
            conditions: Conditions::default(),
            quota: Quota::default(),
            checks: Vec::new(),
            note: String::new(),
        }
    }

    pub fn display(&self) -> &str {
        if self.label.trim().is_empty() {
            "例外"
        } else {
            self.label.trim()
        }
    }
}

/// 临时窗口：在一段时间内放开某些动作，到点自动收回。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub id: String,
    pub scope: Scope,
    #[serde(default)]
    pub actions: Vec<ActionClass>,
    pub until: u64,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub note: String,
}

impl Window {
    pub fn live(&self, now: u64) -> bool {
        self.until > now
    }

    pub fn covers(&self, action: ActionClass, cwd: &str, source: &str, now: u64) -> bool {
        self.live(now) && self.scope.applies(cwd, source) && self.actions.contains(&action)
    }
}

/// 一次裁决的结果。
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub verdict: Verdict,
    /// 谁定的：基线 / 某条例外 / 某个窗口。写进台账和提示词。
    pub by: String,
    /// 这条例外附带的授予条件（只有 `Allow` 时才有意义）。
    pub conditions: Option<Conditions>,
    pub quota: Option<Quota>,
}

impl Decision {
    pub fn allowed(&self) -> bool {
        self.verdict == Verdict::Allow
    }
}

/// 授权表：一份基线 + 若干例外 + 若干临时窗口。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    /// 出厂基线。界面上「跟随默认」落到这里。
    pub baseline: BTreeMap<ActionClass, Verdict>,
    /// 按项目 / 来源（以及全局）的例外。同一作用域最多一条。
    pub rules: Vec<Rule>,
    /// 临时窗口。
    pub windows: Vec<Window>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            baseline: ActionClass::ALL
                .into_iter()
                .map(|a| (a, a.baseline_verdict()))
                .collect(),
            rules: Vec::new(),
            windows: Vec::new(),
        }
    }
}

impl Policy {
    /// 把整张表补全：缺的基线格子按出厂补，去掉重复作用域，清掉过期窗口。
    pub fn normalize(&mut self) {
        for a in ActionClass::ALL {
            self.baseline
                .entry(a)
                .or_insert_with(|| a.baseline_verdict());
        }
        // 同一作用域只留最后一条（界面按作用域编辑，不应出现两条）。
        let mut seen: Vec<Scope> = Vec::new();
        let mut keep = Vec::with_capacity(self.rules.len());
        for rule in self.rules.drain(..).rev() {
            if seen.iter().any(|s| s.same_place(&rule.scope)) {
                continue;
            }
            seen.push(rule.scope.clone());
            keep.push(rule);
        }
        keep.reverse();
        self.rules = keep;
        let now = now_ms();
        self.windows.retain(|w| w.live(now));
        for rule in &mut self.rules {
            // 只有全局例外能和基线比「是不是多余」。项目/来源的覆盖即使等于基线
            // 也可能是有意的收紧（全局放开了推送，这个项目改回「问我」），不能删。
            if matches!(rule.scope, Scope::Global) {
                rule.overrides
                    .retain(|a, v| self.baseline.get(a).copied().unwrap_or(Verdict::Ask) != *v);
            }
        }
    }

    /// 某个动作在某个项目 / 来源下的最终裁决。
    pub fn decide(&self, action: ActionClass, cwd: &str, source: &str, now: u64) -> Decision {
        // 先看所有适用的例外。Deny 是硬否决：任何一层写了禁止，就是禁止。
        let mut matching: Vec<&Rule> = self
            .rules
            .iter()
            .filter(|r| r.scope.applies(cwd, source))
            .collect();
        matching.sort_by_key(|r| r.scope.specificity());

        if let Some(rule) = matching
            .iter()
            .rev()
            .find(|r| r.overrides.get(&action) == Some(&Verdict::Deny))
        {
            return Decision {
                verdict: Verdict::Deny,
                by: format!("例外「{}」", rule.display()),
                conditions: None,
                quota: None,
            };
        }

        // 再取最具体的一条写了这个格子的例外。
        if let Some(rule) = matching.iter().rev().find(|r| {
            r.overrides
                .get(&action)
                .is_some_and(|v| *v != Verdict::Deny)
        }) {
            let verdict = rule.overrides.get(&action).copied().unwrap_or(Verdict::Ask);
            return self.apply_window(
                action,
                cwd,
                source,
                now,
                Decision {
                    verdict,
                    by: format!("例外「{}」", rule.display()),
                    conditions: Some(rule.conditions.clone()),
                    quota: Some(rule.quota.clone()),
                },
            );
        }

        // 窗口可以临时放开一个本来要问的动作。
        self.apply_window(
            action,
            cwd,
            source,
            now,
            Decision {
                verdict: self
                    .baseline
                    .get(&action)
                    .copied()
                    .unwrap_or_else(|| action.baseline_verdict()),
                by: "基线".into(),
                conditions: None,
                quota: None,
            },
        )
    }

    fn apply_window(
        &self,
        action: ActionClass,
        cwd: &str,
        source: &str,
        now: u64,
        mut d: Decision,
    ) -> Decision {
        if d.verdict == Verdict::Allow {
            return d;
        }
        if let Some(w) = self
            .windows
            .iter()
            .filter(|w| w.covers(action, cwd, source, now))
            .max_by_key(|w| w.scope.specificity())
        {
            d.verdict = Verdict::Allow;
            d.by = format!("临时窗口（到 {}）", crate::schedules::fmt_local(w.until));
            d.conditions = None;
            d.quota = None;
        }
        d
    }

    pub fn allows(&self, action: ActionClass, cwd: &str, source: &str, now: u64) -> bool {
        self.decide(action, cwd, source, now).allowed()
    }

    /// 这张工单当前能自决的动作（提示词与界面共用）。
    pub fn allowed_for(&self, t: &TicketRef<'_>, now: u64) -> Vec<ActionClass> {
        ActionClass::ALL
            .into_iter()
            .filter(|a| self.decide(*a, t.cwd, t.source, now).allowed())
            .filter(|a| t.narrowed.is_empty() || t.narrowed.contains(a))
            .collect()
    }

    /// 子工单能继承的授权：父授权 ∩ 请求 ∩ 这张单子。期限不继承 —— 窗口是临时的。
    pub fn narrow(
        &self,
        requested: &[ActionClass],
        cwd: &str,
        source: &str,
        now: u64,
    ) -> Vec<ActionClass> {
        requested
            .iter()
            .copied()
            .filter(|a| self.decide(*a, cwd, source, now).allowed())
            .collect()
    }

    /// 某个项目 / 来源该跑哪些验证命令：最具体且写了检查的那条例外。
    pub fn checks_for(&self, cwd: &str, source: &str) -> Vec<String> {
        self.rules
            .iter()
            .filter(|r| r.scope.applies(cwd, source) && !r.checks.is_empty())
            .max_by_key(|r| r.scope.specificity())
            .map(|r| r.checks.clone())
            .unwrap_or_default()
    }

    /// 找一条作用域例外。
    pub fn rule(&self, scope: &Scope) -> Option<&Rule> {
        self.rules.iter().find(|r| r.scope.same_place(scope))
    }

    pub fn rule_mut(&mut self, scope: &Scope) -> Option<&mut Rule> {
        self.rules.iter_mut().find(|r| r.scope.same_place(scope))
    }

    /// 写一格。`None` = 跟随基线（删掉这条覆盖）。
    pub fn set(&mut self, scope: &Scope, action: ActionClass, verdict: Option<Verdict>) {
        let exists = self.rules.iter().any(|r| r.scope.same_place(scope));
        if !exists {
            if verdict.is_none() {
                return;
            }
            self.rules.push(Rule::new(scope.clone()));
        }
        let Some(rule) = self.rule_mut(scope) else {
            return;
        };
        match verdict {
            Some(v) => {
                rule.overrides.insert(action, v);
            }
            None => {
                rule.overrides.remove(&action);
            }
        }
        if rule.overrides.is_empty()
            && rule.conditions.is_empty()
            && rule.quota.is_empty()
            && rule.checks.is_empty()
            && rule.note.trim().is_empty()
            && !matches!(scope, Scope::Global)
        {
            self.rules.retain(|r| !r.scope.same_place(scope));
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut seen: Vec<&Scope> = Vec::new();
        for r in &self.rules {
            if seen.iter().any(|s| s.same_place(&r.scope)) {
                return Err(format!("作用域「{}」有两条例外", r.scope.label()));
            }
            seen.push(&r.scope);
            if r.id.trim().is_empty() {
                return Err("例外要有 id".into());
            }
            for (a, v) in &r.overrides {
                // 基线是「允许」的格子，允许写成禁止或问我；基线是「问我」的格子，
                // 允许写成允许 —— 但必须带上条件或配额，否则等于把不可逆动作永久放开。
                if *v == Verdict::Allow
                    && matches!(a.risk(), Risk::Irreversible)
                    && r.conditions.is_empty()
                    && r.quota.is_empty()
                {
                    return Err(format!(
                        "「{}」默认是要问你的：要放开，至少给它一个条件或次数上限",
                        a.label()
                    ));
                }
            }
        }
        for w in &self.windows {
            if w.actions.is_empty() {
                return Err("临时窗口至少要选一个动作".into());
            }
            if w.id.trim().is_empty() {
                return Err("窗口要有 id".into());
            }
        }
        for c in self
            .rules
            .iter()
            .flat_map(|r| r.conditions.spend_per_action)
        {
            if c < 0.0 {
                return Err("花钱上限不能是负数".into());
            }
        }
        Ok(())
    }

    /// 给提示词看的摘要。
    pub fn describe(&self, cwd: &str, source: &str, now: u64) -> String {
        let mut out = String::new();
        let allowed: Vec<&str> = ActionClass::ALL
            .iter()
            .filter(|a| self.decide(**a, cwd, source, now).allowed())
            .map(|a| a.label())
            .collect();
        let asked: Vec<&str> = ActionClass::ALL
            .iter()
            .filter(|a| self.decide(**a, cwd, source, now).verdict == Verdict::Ask)
            .map(|a| a.label())
            .collect();
        let denied: Vec<&str> = ActionClass::ALL
            .iter()
            .filter(|a| self.decide(**a, cwd, source, now).verdict == Verdict::Deny)
            .map(|a| a.label())
            .collect();
        out.push_str(&format!(
            "可自决：{}；要问：{}",
            or_none(&allowed),
            or_none(&asked)
        ));
        if !denied.is_empty() {
            out.push_str(&format!("；禁止：{}", denied.join("、")));
        }
        if let Some(rule) = self
            .rules
            .iter()
            .filter(|r| r.scope.applies(cwd, source) && !matches!(r.scope, Scope::Global))
            .max_by_key(|r| r.scope.specificity())
        {
            if !rule.conditions.is_empty() {
                out.push_str(&format!("；条件：{}", rule.conditions.describe()));
            }
            if !rule.quota.is_empty() {
                out.push_str(&format!("；配额：{}", rule.quota.describe()));
            }
        }
        for w in self
            .windows
            .iter()
            .filter(|w| w.live(now) && w.scope.applies(cwd, source))
        {
            out.push_str(&format!(
                "；临时放开 {} 到 {}",
                w.actions
                    .iter()
                    .map(|a| a.label())
                    .collect::<Vec<_>>()
                    .join("、"),
                crate::schedules::fmt_local(w.until)
            ));
        }
        out
    }

    /// 从旧版「授权书」迁移。返回是否真的迁移了东西。
    pub fn migrate(&mut self, legacy: &[LegacyCharter]) -> bool {
        if legacy.is_empty() {
            return false;
        }
        let now = now_ms();
        for old in legacy {
            // 不可逆动作如果靠的是限期授予，只进窗口，不进长期例外。
            let mut window_actions = Vec::new();
            let rule_scope = old.scope.clone();
            for a in &old.may {
                // 不可逆动作绝不迁成长期例外：还在期限内的进窗口，过期的就让它过去。
                if matches!(a.risk(), Risk::Irreversible) {
                    if old.expires_at.is_some_and(|t| t > now) {
                        window_actions.push(*a);
                    }
                    continue;
                }
                if a.baseline_verdict() != Verdict::Allow {
                    self.set(&rule_scope, *a, Some(Verdict::Allow));
                }
            }
            for a in &old.must_ask {
                if a.baseline_verdict() == Verdict::Allow {
                    self.set(&rule_scope, *a, Some(Verdict::Ask));
                }
            }
            // 只迁真有用的东西。旧版的子工单授权书往往只剩一个名字（可做的都是
            // 基线本来就允许的），那种不该在新表里留一列空壳。
            let mut touched = self.rules.iter().any(|r| r.scope.same_place(&rule_scope));
            if !old.checks.is_empty() || !old.note.trim().is_empty() {
                if !touched {
                    self.rules.push(Rule::new(rule_scope.clone()));
                    touched = true;
                }
                if let Some(r) = self.rule_mut(&rule_scope) {
                    if r.checks.is_empty() {
                        r.checks = old.checks.clone();
                    }
                    if r.note.trim().is_empty() {
                        r.note = old.note.clone();
                    }
                }
            }
            if touched
                && !old.name.trim().is_empty()
                && !matches!(rule_scope, Scope::Global)
                && let Some(r) = self.rule_mut(&rule_scope)
            {
                r.label = old.name.clone();
            }
            if !window_actions.is_empty() {
                self.windows.push(Window {
                    id: format!("win_{}", now_ms()),
                    scope: old.scope.clone(),
                    actions: window_actions,
                    until: old.expires_at.unwrap_or(now),
                    created_at: now,
                    note: format!("从「{}」迁移", old.name),
                });
            }
        }
        self.normalize();
        true
    }
}

fn or_none(v: &[&str]) -> String {
    if v.is_empty() {
        "（无）".into()
    } else {
        v.join("、")
    }
}

impl Conditions {
    pub fn describe(&self) -> String {
        if self.unrestricted {
            return "不限条件".into();
        }
        let mut parts = Vec::new();
        if !self.push_branches.is_empty() {
            parts.push(format!("只在 {} 分支推", self.push_branches.join(" / ")));
        }
        if !self.message_targets.is_empty() {
            parts.push(format!("只发给 {}", self.message_targets.join(" / ")));
        }
        if !self.delete_paths.is_empty() {
            parts.push(format!("只删 {}", self.delete_paths.join(" / ")));
        }
        if let Some(v) = self.spend_per_action {
            parts.push(format!("单次不超过 {v}"));
        }
        if parts.is_empty() {
            "不限".into()
        } else {
            parts.join("，")
        }
    }
}

impl Quota {
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(n) = self.per_hour {
            parts.push(format!("每小时最多 {n} 次"));
        }
        if let Some(n) = self.per_day {
            parts.push(format!("每天最多 {n} 次"));
        }
        if parts.is_empty() {
            "不限".into()
        } else {
            parts.join("，")
        }
    }
}

/// 工单里与授权有关的那几项。避免 charter 依赖整个 `Ticket`。
pub struct TicketRef<'a> {
    pub cwd: &'a str,
    pub source: &'a str,
    /// 子工单从父单继承到的更窄范围；空 = 不额外收窄。
    pub narrowed: &'a [ActionClass],
}

/// 旧版授权书。只为迁移保留，新代码不再写这个形状。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LegacyCharter {
    pub id: String,
    pub name: String,
    pub scope: Scope,
    pub may: Vec<ActionClass>,
    pub must_ask: Vec<ActionClass>,
    pub checks: Vec<String>,
    pub granted: LegacyGrant,
    pub expires_at: Option<u64>,
    pub note: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacyGrant {
    #[default]
    Default,
    User,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p() -> Policy {
        Policy::default()
    }

    #[test]
    fn the_baseline_is_narrow() {
        let p = p();
        assert!(p.allows(ActionClass::EditCode, "/p", "", 1));
        assert!(p.allows(ActionClass::RunChecks, "/p", "", 1));
        assert!(!p.allows(ActionClass::Push, "/p", "", 1));
        assert!(!p.allows(ActionClass::SendMessage, "/p", "", 1));
        assert!(!p.allows(ActionClass::DeleteFiles, "/p", "", 1));
    }

    #[test]
    fn project_exceptions_only_override_the_cells_they_touch() {
        let mut p = p();
        p.set(
            &Scope::Project("/p".into()),
            ActionClass::Push,
            Some(Verdict::Allow),
        );
        // 项目里放开了推送，别的格子仍按基线走。
        assert!(p.allows(ActionClass::Push, "/p", "", 1));
        assert!(p.allows(ActionClass::EditCode, "/p", "", 1));
        assert!(!p.allows(ActionClass::SendMessage, "/p", "", 1));
        // 别的项目不受影响。
        assert!(!p.allows(ActionClass::Push, "/other", "", 1));
    }

    #[test]
    fn a_global_exception_no_longer_gets_shadowed_by_a_project_one() {
        let mut p = p();
        p.set(&Scope::Global, ActionClass::Push, Some(Verdict::Allow));
        p.set(
            &Scope::Project("/p".into()),
            ActionClass::EditCode,
            Some(Verdict::Ask),
        );
        // 项目例外只改了「改代码」，没有把全局的「推送」盖掉。
        assert!(p.allows(ActionClass::Push, "/p", "", 1));
        assert!(!p.allows(ActionClass::EditCode, "/p", "", 1));
    }

    #[test]
    fn deny_is_a_hard_veto() {
        let mut p = p();
        p.set(&Scope::Global, ActionClass::Push, Some(Verdict::Allow));
        p.set(
            &Scope::Project("/p".into()),
            ActionClass::Push,
            Some(Verdict::Deny),
        );
        assert!(!p.allows(ActionClass::Push, "/p", "", 1));
        assert!(p.allows(ActionClass::Push, "/other", "", 1));
    }

    #[test]
    fn a_window_upgrades_ask_for_its_term_only() {
        let mut p = p();
        p.windows.push(Window {
            id: "w".into(),
            scope: Scope::Global,
            actions: vec![ActionClass::Push],
            until: 1_000,
            created_at: 1,
            note: String::new(),
        });
        assert!(p.allows(ActionClass::Push, "/p", "", 500));
        assert!(!p.allows(ActionClass::Push, "/p", "", 2_000));
        assert!(!p.allows(ActionClass::SendMessage, "/p", "", 500));
    }

    #[test]
    fn conditions_gate_a_grant() {
        let mut p = p();
        let scope = Scope::Project("/p".into());
        p.set(&scope, ActionClass::Push, Some(Verdict::Allow));
        p.rule_mut(&scope).unwrap().conditions.push_branches = vec!["feat/*".into()];
        assert!(p.allows(ActionClass::Push, "/p", "", 1));
        let d = p.decide(ActionClass::Push, "/p", "", 1);
        d.conditions
            .unwrap()
            .check(ActionClass::Push, "git push -u origin feat/login")
            .unwrap();
        let err = p
            .decide(ActionClass::Push, "/p", "", 1)
            .conditions
            .unwrap()
            .check(ActionClass::Push, "git push origin main")
            .unwrap_err();
        assert!(err.contains("main"));
    }

    #[test]
    fn a_branch_less_push_is_not_covered() {
        let mut p = p();
        let scope = Scope::Global;
        p.set(&scope, ActionClass::Push, Some(Verdict::Allow));
        p.rule_mut(&scope).unwrap().conditions.push_branches = vec!["main".into()];
        let d = p.decide(ActionClass::Push, "/p", "", 1);
        assert!(
            d.conditions
                .unwrap()
                .check(ActionClass::Push, "git push")
                .is_err()
        );
    }

    #[test]
    fn quota_counts_against_recent_uses() {
        let q = Quota {
            per_hour: Some(2),
            per_day: Some(5),
        };
        assert!(q.check(Usage { hour: 1, day: 1 }).is_ok());
        assert!(q.check(Usage { hour: 2, day: 2 }).is_err());
        assert!(q.check(Usage { hour: 0, day: 5 }).is_err());
    }

    #[test]
    fn a_child_can_only_narrow() {
        let mut p = p();
        p.set(&Scope::Global, ActionClass::Push, Some(Verdict::Allow));
        let narrowed = p.narrow(
            &[
                ActionClass::EditCode,
                ActionClass::Push,
                ActionClass::SendMessage,
            ],
            "/p",
            "",
            1,
        );
        assert_eq!(narrowed, vec![ActionClass::EditCode, ActionClass::Push]);
        let t = TicketRef {
            cwd: "/p",
            source: "",
            narrowed: &[ActionClass::EditCode],
        };
        assert_eq!(p.allowed_for(&t, 1), vec![ActionClass::EditCode]);
    }

    #[test]
    fn checks_follow_the_most_specific_rule() {
        let mut p = p();
        p.rule_mut(&Scope::Global);
        p.rules.push(Rule {
            checks: vec!["global".into()],
            ..Rule::new(Scope::Global)
        });
        p.rules.push(Rule {
            checks: vec!["project".into()],
            ..Rule::new(Scope::Project("/p".into()))
        });
        assert_eq!(p.checks_for("/p", ""), vec!["project"]);
        assert_eq!(p.checks_for("/other", ""), vec!["global"]);
    }

    #[test]
    fn validate_requires_conditions_for_a_permanent_irreversible_grant() {
        let mut p = p();
        p.set(&Scope::Global, ActionClass::Push, Some(Verdict::Allow));
        assert!(p.validate().is_err());
        p.rule_mut(&Scope::Global).unwrap().conditions.push_branches = vec!["feat/*".into()];
        p.validate().unwrap();
    }

    #[test]
    fn legacy_charters_migrate_into_rules_and_windows() {
        let mut p = p();
        let now = now_ms();
        let legacy = vec![
            LegacyCharter {
                name: "默认授权".into(),
                scope: Scope::Global,
                may: vec![
                    ActionClass::Inspect,
                    ActionClass::EditCode,
                    ActionClass::Push,
                    ActionClass::SendMessage,
                ],
                must_ask: vec![ActionClass::DeleteFiles],
                checks: vec!["cargo test".into()],
                granted: LegacyGrant::User,
                expires_at: Some(now + 60_000),
                note: String::new(),
                ..Default::default()
            },
            LegacyCharter {
                name: "子工单授权 · #117".into(),
                scope: Scope::Project("/p".into()),
                may: vec![ActionClass::EditCode],
                must_ask: Vec::new(),
                granted: LegacyGrant::Default,
                ..Default::default()
            },
        ];
        assert!(p.migrate(&legacy));
        // 可逆动作进了长期例外。
        assert!(p.allows(ActionClass::EditCode, "/", "", now));
        // 不可逆动作只进了窗口，期限内有效，过期就没。
        assert!(p.allows(ActionClass::Push, "/", "", now + 1_000));
        assert!(!p.allows(ActionClass::Push, "/", "", now + 120_000));
        assert_eq!(p.checks_for("/", ""), vec!["cargo test"]);
        // 项目名的例外也迁过来了，但不会盖掉全局的窗口。
        assert!(p.allows(ActionClass::Push, "/p", "", now + 1_000));
    }

    #[test]
    fn expired_windows_are_pruned() {
        let mut p = p();
        p.windows.push(Window {
            id: "old".into(),
            scope: Scope::Global,
            actions: vec![ActionClass::Push],
            until: 1,
            created_at: 1,
            note: String::new(),
        });
        p.normalize();
        assert!(p.windows.is_empty());
    }

    #[test]
    fn a_project_can_tighten_a_global_grant() {
        let mut p = p();
        p.set(&Scope::Global, ActionClass::Push, Some(Verdict::Allow));
        p.rule_mut(&Scope::Global).unwrap().conditions.push_branches = vec!["*".into()];
        p.set(
            &Scope::Project("/p".into()),
            ActionClass::Push,
            Some(Verdict::Ask),
        );
        p.normalize();
        assert!(p.allows(ActionClass::Push, "/other", "", 1));
        assert!(!p.allows(ActionClass::Push, "/p", "", 1), "项目可以收紧");
    }

    #[test]
    fn an_explicit_unrestricted_grant_is_allowed() {
        let mut p = p();
        p.set(&Scope::Global, ActionClass::Push, Some(Verdict::Allow));
        p.rule_mut(&Scope::Global).unwrap().conditions.unrestricted = true;
        p.validate().unwrap();
        assert!(p.allows(ActionClass::Push, "/p", "", 1));
        assert!(
            p.decide(ActionClass::Push, "/p", "", 1)
                .conditions
                .unwrap()
                .check(ActionClass::Push, "git push origin main")
                .is_ok()
        );
        assert_eq!(
            p.decide(ActionClass::Push, "/p", "", 1)
                .conditions
                .unwrap()
                .describe(),
            "不限条件"
        );
    }

    #[test]
    fn a_costly_action_does_not_need_a_condition() {
        let mut p = p();
        p.set(
            &Scope::Global,
            ActionClass::AddDependency,
            Some(Verdict::Allow),
        );
        p.validate().unwrap();
    }

    #[test]
    fn migration_never_creates_a_standing_irreversible_grant() {
        let mut p = p();
        let legacy = vec![LegacyCharter {
            name: "手改过的".into(),
            scope: Scope::Global,
            may: vec![ActionClass::Push],
            granted: LegacyGrant::User,
            expires_at: None,
            ..Default::default()
        }];
        p.migrate(&legacy);
        assert!(!p.allows(ActionClass::Push, "/", "", now_ms()));
        p.validate().unwrap();
    }

    #[test]
    fn an_expired_legacy_irreversible_grant_does_not_come_back() {
        let mut p = p();
        let legacy = vec![LegacyCharter {
            name: "旧的".into(),
            scope: Scope::Global,
            may: vec![ActionClass::Push],
            granted: LegacyGrant::User,
            expires_at: Some(1),
            ..Default::default()
        }];
        p.migrate(&legacy);
        assert!(!p.allows(ActionClass::Push, "/", "", now_ms()));
    }
}
