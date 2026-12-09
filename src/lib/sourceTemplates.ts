// 观察源模板：给「还没想好命令长什么样」的人一个起点。
//
// 不直接建源。每条模板是一段写给卡特的话 —— 点一下就切到助理对话、把它摆进输入框。
// 原因很简单：观察源的核心是那条命令，而命令要贴着用户的环境（装没装 gh / dws、
// 盯哪个群、哪个仓库）。让卡特先跑一遍、把命令和几行真实输出摆出来，用户确认后再存，
// 比在表单里硬填一条跑不通的命令靠谱。
//
// 与「交给卡特」同一套飞入动效：卡片从按下的地方飞进输入框，人知道东西到哪儿去了。

import { activeLocale } from "./i18nContext";

export type SourceTemplate = {
  id: string;
  name: string;
  /** 一句话说明它在盯什么，悬停时显示。 */
  blurb: string;
  /** 摆进助理对话输入框的话。用户可以改完再发。 */
  prompt: string;
};

/**
 * 模板文案。
 *
 * 提示词是**摆进输入框给模型看的话**，所以也跟着界面语言走：英文界面里写中文，
 * 用户先得在框里翻译一遍才能改。工具名（board_new、assistant_source_save）与
 * 命令不动 —— 那些是协议的一部分。
 */

const ZH_TEMPLATES: SourceTemplate[] = [
  {
    id: "dingtalk",
    name: "钉钉重要消息",
    blurb: "群里 @我、加急、私聊等回复、分给我的待办",
    prompt: `帮我加一个观察源，盯钉钉里的重要消息。

先用 dws 查一下我所在的群和最近的会话，确认哪些消息算「需要我处理」：@我、加急 / DING、私聊里等回复的、还有分给我的待办。然后把它们整理成一条能反复跑、每行输出一件事的命令（带群名 / 发件人 / 摘要 / 时间）。

名字用「钉钉重要消息」，每 5 分钟检查一次。先给我看命令和几行真实输出，我确认后再用 assistant_source_save 存下来。`,
  },
  {
    id: "github",
    name: "GitHub 通知",
    blurb: "被 @、review requested、assigned、CI 失败",
    prompt: `帮我加一个观察源，盯 GitHub 上等我处理的通知。

先跑 gh api notifications 看看输出长什么样，把它整理成一条每行输出一件事的命令（仓库、类型、标题、原因、时间），只留需要我动手的（mention / review_requested / assigned / ci_activity）。

名字用「GitHub 通知」，每 5 分钟检查一次。先给我看命令和几行真实输出，我确认后再用 assistant_source_save 存下来。`,
  },
  {
    id: "ci",
    name: "主干 CI 失败",
    blurb: "主分支上最新一次失败的流水线",
    prompt: `帮我加一个观察源，盯主干分支的 CI 失败。

用 gh run list 查 main 分支最近的失败记录，整理成每行一件事（run id、失败的工作流、标题、时间）。只要失败，不要把成功和进行中的也报出来。

名字用「主干 CI 失败」，每 10 分钟检查一次。先给我看命令和几行真实输出，我确认后再用 assistant_source_save 存下来。`,
  },
  {
    id: "review",
    name: "等我评审的 PR",
    blurb: "review requested 指向我的、还开着的 PR",
    prompt: `帮我加一个观察源，盯等我评审的 PR。

用 gh search prs --review-requested=@me 查还开着的，整理成每行一件事（仓库#编号、标题、更新时间）。已经评审过或已合并的不要再报。

名字用「待我评审的 PR」，每 15 分钟检查一次。先给我看命令和几行真实输出，我确认后再用 assistant_source_save 存下来。`,
  },
];

const EN_TEMPLATES: SourceTemplate[] = [
  {
    id: "dingtalk",
    name: "Important DingTalk messages",
    blurb: "@mentions, urgent, private chats awaiting a reply, todos assigned to me",
    prompt: `Add an observation source that watches DingTalk for important messages.

First use dws to look at the groups I am in and my recent chats, and decide which messages count as "needs my attention": @mentions, urgent / DING, private chats waiting on my reply, and todos assigned to me. Then turn that into a command that can run repeatedly and prints one item per line (group / sender / summary / time).

Name it "Important DingTalk messages" and check every 5 minutes. Show me the command and a few lines of real output first; once I confirm, save it with assistant_source_save.`,
  },
  {
    id: "github",
    name: "GitHub notifications",
    blurb: "Mentions, review requests, assignments, CI failures",
    prompt: `Add an observation source that watches GitHub for notifications addressed to me.

First run gh api notifications to see what the output looks like, then turn it into a command that prints one item per line (repo, type, title, reason, time), keeping only what needs my action (mention / review_requested / assigned / ci_activity).

Name it "GitHub notifications" and check every 5 minutes. Show me the command and a few lines of real output first; once I confirm, save it with assistant_source_save.`,
  },
  {
    id: "ci",
    name: "Main branch CI failures",
    blurb: "The latest failed pipeline on the main branch",
    prompt: `Add an observation source that watches for CI failures on the main branch.

Use gh run list to find recent failures on main and print one item per line (run id, failed workflow, title, time). Only failures — do not report successes or in-progress runs.

Name it "Main branch CI failures" and check every 10 minutes. Show me the command and a few lines of real output first; once I confirm, save it with assistant_source_save.`,
  },
  {
    id: "review",
    name: "PRs awaiting my review",
    blurb: "Open PRs with a review request pointing at me",
    prompt: `Add an observation source that watches for PRs awaiting my review.

Use gh search prs --review-requested=@me to find the open ones and print one item per line (repo#number, title, updated time). Do not report PRs I already reviewed or that were merged.

Name it "PRs awaiting my review" and check every 15 minutes. Show me the command and a few lines of real output first; once I confirm, save it with assistant_source_save.`,
  },
];

export const SOURCE_TEMPLATES: SourceTemplate[] =
  activeLocale() === "zh" ? ZH_TEMPLATES : EN_TEMPLATES;
