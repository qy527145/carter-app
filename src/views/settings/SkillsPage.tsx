// 技能页：查看 / 启停 / 新建 / 编辑 / 删除，以及**扫描路径**的管理。
//
// ## 单个技能的启停为什么是把目录搬走
//
// carter 的 `parse_skill_md` 只认 frontmatter 的 name / description / allowed-tools，
// 多写一个 `enabled: false` 会被当成未知键**静默忽略**，技能照样加载。
// 所以单技能启停落在文件系统上：目录在 `skills/` 与 `skills.disabled/` 之间搬
// （后端 `skills.rs` 做的，项目级与用户级各一套）。页面上要说清这一点，
// 否则用户去文件管理器里会找不到自己刚停用的技能。
//
// ## 三类来源：项目 → 用户 → 外部，取并集
//
// * 项目级 `<会话 cwd>/.carter/skills`：从 cwd 往上找最近的 `.carter/skills`，
//   找不到就把 cwd 自己当成项目根。跟着会话走，优先级最高。
// * 用户级 `~/.carter/skills`：本应用自己的目录。
// * 外部扫描路径：还能加别的技能父目录 —— Claude Code 的 `~/.claude/skills`、
//   Codex 的 `~/.codex/skills`，或任意自定义路径。
//
// 三者**取并集**、按名字去重、先出现者胜。项目级与用户级都可写；外部根只读。
//
// 列表**不去重**：被同名技能挡住的那一行也列出来并标明是谁挡的。藏起来的话，用户就
// 看不出「我 Codex 里那个技能为什么不生效」—— 而那正是最需要解释的状态。
//
// 外部路径是别人的目录（Claude Code / Codex 自己的），所以那边的技能**只能看和忽略**：
// 不提供编辑与删除，开关走的是「按名字忽略」，而不是把目录搬走。页面上要把这条写出来，
// 否则用户会以为按钮丢了。
//
// 扫描路径存在 `~/.carter-app/settings.json`，**只对本应用生效** ——
// carter 命令行读不到它，也不会受它影响。

import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { FolderPlus, Pencil, Plus, Sparkles, Trash, X } from "lucide-react";
import { useEffect, useState } from "react";
import { Button, IconButton } from "../../components/ui/Button";
import { Field, Input, Segmented, Switch, Textarea } from "../../components/ui/Input";
import { Badge, Banner, Card, ConfirmDialog, Modal } from "../../components/ui/Panel";
import {
  type AppSettings,
  addSkillRoot,
  deleteSkill,
  listSkills,
  readSkill,
  removeSkillRoot,
  type SkillListing,
  type SkillRoot,
  type SkillRootKind,
  type SkillRow,
  saveSkill,
  setSkillsEnabled,
  toggleSkill,
} from "../../lib/api";
import { useT } from "../../lib/i18n";
import { isImeComposing } from "../../lib/ime";
import { toastError, toastOk } from "../../lib/toast";
import { useAsync } from "../../lib/useAsync";
import { useStore } from "../../store";
import { AsyncBody, PageIntro, PageTitle } from "./AsyncBody";

/** 技能编辑弹窗：frontmatter 的三个键 + 正文。只服务可写的根（项目 / 用户）。 */
function SkillEditor({
  editing,
  targets,
  cwd,
  onClose,
}: {
  /** `null` = 新建。 */
  editing: SkillRow | null;
  /**
   * 新建时可选的落点。只有用户目录时不给选择 —— 编辑已有技能时跟着它现在所在的
   * 目录走，不需要问。
   */
  targets: { path: string; label: string }[];
  /** 当前会话的 cwd：项目级根靠它定位。 */
  cwd: string | null;
  onClose: (changed: boolean) => void;
}) {
  const t = useT();
  const [target, setTarget] = useState(targets[0]?.path ?? "");
  // 列表可能比弹窗晚回来（从别处点开）：落点补一次默认值。
  useEffect(() => {
    if (!editing && !target && targets.length > 0) setTarget(targets[0].path);
  }, [editing, target, targets]);
  const [name, setName] = useState(editing?.name ?? "");
  const [description, setDescription] = useState(editing?.description ?? "");
  const [allowed, setAllowed] = useState((editing?.allowed_tools ?? []).join(", "));
  const [body, setBody] = useState("");
  const [saving, setSaving] = useState(false);

  // 正文按需拉：列表接口只带 frontmatter，正文可能很大。
  useEffect(() => {
    if (!editing) return;
    let cancelled = false;
    readSkill(editing.name, editing.source, cwd)
      .then((b) => !cancelled && setBody(b))
      .catch((e) => !cancelled && toastError(e));
    return () => {
      cancelled = true;
    };
  }, [editing, cwd]);

  const valid = name.trim() !== "";

  async function submit() {
    setSaving(true);
    try {
      await saveSkill(
        {
          name: name.trim(),
          description: description.trim(),
          allowed_tools: allowed
            .split(",")
            .map((s) => s.trim())
            .filter(Boolean),
          body,
          // 编辑已有技能：回到它现在所在的那个根（停用侧也照原样，别顺手启用）。
          // 新建：用户在下面选的落点。
          source: editing ? editing.source : target || null,
        },
        cwd,
      );
      onClose(true);
    } catch (e) {
      toastError(e);
    } finally {
      setSaving(false);
    }
  }

  return (
    <Modal
      title={editing ? t("skills.editTitle", { name: editing.name }) : t("skills.new")}
      onClose={() => onClose(false)}
      width={600}
      footer={
        <>
          <Button onClick={() => onClose(false)} disabled={saving}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={submit} disabled={!valid || saving}>
            {saving ? t("common.saving") : t("common.save")}
          </Button>
        </>
      }
    >
      <Field label={t("skills.name")} hint={t("skills.nameHint")}>
        <Input
          mono
          value={name}
          onChange={(e) => setName(e.target.value)}
          disabled={editing !== null}
          placeholder={t("skills.namePlaceholder")}
        />
      </Field>

      {!editing && targets.length > 1 && (
        <Field label={t("skills.saveTo")} hint={t("skills.saveToHint")}>
          <Segmented
            value={target}
            options={targets.map((opt) => ({ id: opt.path, label: opt.label }))}
            onChange={setTarget}
          />
        </Field>
      )}

      <Field label={t("skills.description")} hint={t("skills.descriptionHint")}>
        <Input
          value={description}
          onChange={(e) => setDescription(e.target.value)}
          placeholder={t("skills.descriptionPlaceholder")}
        />
      </Field>

      <Field label={t("skills.allowedTools")} hint={t("skills.allowedToolsHint")}>
        <Input
          mono
          value={allowed}
          onChange={(e) => setAllowed(e.target.value)}
          placeholder="read_file, bash"
        />
      </Field>

      <Field label={t("skills.body")} hint={t("skills.bodyHint")}>
        <Textarea
          rows={12}
          value={body}
          onChange={(e) => setBody(e.target.value)}
          placeholder={t("skills.bodyPlaceholder")}
        />
      </Field>
    </Modal>
  );
}

/** 一条扫描路径：路径 + 「扫到多少、为什么没全生效」的计数 + 移除。 */
function RootRow({ r, busy, onRemove }: { r: SkillRoot; busy: boolean; onRemove: () => void }) {
  const t = useT();
  // 项目根是自动发现的，删不掉；用户目录恒在；只有外部根能移除。
  const removable = r.source === "external";
  return (
    <div className="flex items-start gap-2 border-t border-edge pt-2 first:border-t-0 first:pt-0">
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1.5">
          <span className="mono truncate text-[11px] text-ink" title={r.path}>
            {r.path}
          </span>
          {r.source === "project" && (
            <Badge title={t("skills.projectBadgeTip")}>{t("skills.projectBadge")}</Badge>
          )}
          {r.source === "local" && (
            <Badge title={t("skills.localBadgeTip")}>{t("skills.localBadge")}</Badge>
          )}
        </div>
        <div className="mt-0.5 text-[10px] text-dim">
          {!r.exists
            ? t("skills.missingDir")
            : t("skills.counts", { subdirs: r.subdirs, found: r.found, effective: r.effective }) +
              (r.shadowed > 0 ? t("skills.shadowedCount", { n: r.shadowed }) : "") +
              (r.ignored > 0 ? t("skills.ignoredCount", { n: r.ignored }) : "")}
        </div>
        {r.exists && r.subdirs > 0 && r.found === 0 && (
          <div className="mt-1 text-[10px] text-dim/80">{t("skills.nestedHint")}</div>
        )}
      </div>
      {removable && (
        <IconButton
          title={t("skills.removeRoot", { path: r.path })}
          onClick={onRemove}
          disabled={busy}
        >
          <X size={12} />
        </IconButton>
      )}
    </div>
  );
}

/** 扫描路径区块：预设 + 自定义 + 一览。 */
function ScanRootsCard({
  listing,
  busy,
  onAdd,
  onRemove,
  onUnignore,
}: {
  listing: SkillListing;
  busy: boolean;
  onAdd: (path: string) => void;
  /** 移除一条扫描路径。 */
  onRemove: (path: string) => void;
  /** 恢复一个被忽略的技能名。 */
  onUnignore: (name: string) => void;
}) {
  const t = useT();
  const [custom, setCustom] = useState("");

  async function pick() {
    // 返回值可能是 string | string[] | null（multiple 为 false 时理论上是 string，
    // 但类型上收窄一次更省心），照 Composer 里选工作目录的写法来。
    const dir = await openDialog({ directory: true, multiple: false, title: t("skills.pickDir") });
    if (typeof dir !== "string" || !dir) return;
    onAdd(dir);
  }

  function submitCustom() {
    const v = custom.trim();
    if (!v) return;
    onAdd(v);
    setCustom("");
  }

  return (
    <Card className="space-y-3">
      <div className="flex items-center gap-2">
        <FolderPlus size={13} className="shrink-0 text-tone-violet" />
        <span className="text-sm text-ink">{t("skills.scanRoots")}</span>
        <span className="text-[10px] text-dim">{t("skills.scanRootsHint")}</span>
      </div>

      <div className="space-y-2">
        {listing.roots.map((r) => (
          <RootRow key={r.path} r={r} busy={busy} onRemove={() => onRemove(r.path)} />
        ))}
      </div>

      <div className="space-y-2 border-t border-edge pt-3">
        <div className="text-[10px] text-dim">{t("skills.presets")}</div>
        <div className="flex flex-wrap gap-1.5">
          {listing.presets.map((p) => (
            <Button
              key={p.id}
              size="sm"
              disabled={busy || p.missing.length === 0}
              title={[p.hint, ...p.paths].join("\n")}
              onClick={() => p.missing.forEach(onAdd)}
            >
              <Plus size={12} />
              {p.label}
              {p.missing.length === 0 && ` · ${t("skills.presetAdded")}`}
            </Button>
          ))}
        </div>
      </div>

      <div className="space-y-2 border-t border-edge pt-3">
        <div className="text-[10px] text-dim">{t("skills.customLabel")}</div>
        <div className="flex items-center gap-2">
          <Input
            mono
            value={custom}
            onChange={(e) => setCustom(e.target.value)}
            onKeyDown={(e) => {
              if (isImeComposing(e)) return;
              if (e.key === "Enter") submitCustom();
            }}
            placeholder={t("skills.customPlaceholder")}
            disabled={busy}
          />
          <Button size="sm" disabled={busy || !custom.trim()} onClick={submitCustom}>
            {t("common.add")}
          </Button>
          <Button size="sm" disabled={busy} onClick={() => void pick()}>
            {t("skills.browse")}
          </Button>
        </div>
      </div>

      {listing.ignored_skills.length > 0 && (
        <div className="flex flex-wrap items-center gap-1.5 border-t border-edge pt-3 text-[10px] text-dim">
          <span>{t("skills.ignoredNames")}</span>
          {listing.ignored_skills.map((n) => (
            <button
              key={n}
              type="button"
              title={t("skills.restore")}
              disabled={busy}
              onClick={() => onUnignore(n)}
              className="mono inline-flex items-center gap-1 rounded bg-bubble px-1.5 py-0.5 text-[10px] text-dim transition-colors hover:text-ink disabled:opacity-50"
            >
              {n}
              <X size={9} />
            </button>
          ))}
        </div>
      )}
    </Card>
  );
}

function SkillCard({
  s,
  onEdit,
  onToggle,
  onDelete,
}: {
  s: SkillRow;
  onEdit: () => void;
  onToggle: (v: boolean) => void;
  onDelete: () => void;
}) {
  const t = useT();
  const [confirming, setConfirming] = useState(false);
  // 开关是开的、却没生效 → 被前面的根里同名的那一个挡住了。这时候不给开关：
  // 忽略名单按名字生效，在一个被遮蔽的行上点关闭会连带关掉真正生效的那一个。
  const shadowed = s.enabled && !s.effective;

  return (
    <>
      <Card className="space-y-2">
        <div className="flex items-center gap-2">
          <Sparkles size={13} className="shrink-0 text-tone-violet" />
          <span className="text-sm font-medium text-ink">{s.name}</span>
          {s.scope === "project" && (
            <Badge title={t("skills.projectScopeTip")}>{t("skills.projectBadge")}</Badge>
          )}
          {s.readonly && <Badge title={t("skills.readonlyTip")}>{t("skills.readonlyBadge")}</Badge>}
          {s.allowed_tools.length > 0 && (
            <span className="flex flex-wrap gap-1">
              {s.allowed_tools.map((tool) => (
                <Badge key={tool}>{tool}</Badge>
              ))}
            </span>
          )}
          <span className="ml-auto flex shrink-0 items-center gap-1.5">
            {shadowed ? (
              <Badge tone="orange" title={t("skills.shadowedTip", { by: s.shadowed_by ?? "" })}>
                {t("skills.shadowed")}
              </Badge>
            ) : (
              <Switch
                checked={s.enabled}
                onChange={onToggle}
                label={t("skills.enableLabel", { name: s.name })}
              />
            )}
            {!s.readonly && (
              <>
                <IconButton title={t("common.edit")} onClick={onEdit}>
                  <Pencil size={12} />
                </IconButton>
                <IconButton title={t("common.delete")} onClick={() => setConfirming(true)}>
                  <Trash size={12} />
                </IconButton>
              </>
            )}
          </span>
        </div>
        <div className="text-xs leading-relaxed text-dim">
          {s.description || t("skills.noDescription")}
        </div>
        <div className="mono truncate text-[10px] text-dim/70" title={s.path}>
          {s.path}
        </div>
      </Card>

      {confirming && (
        <ConfirmDialog
          title={t("skills.deleteTitle")}
          danger
          confirmLabel={t("common.confirmDelete")}
          message={t("skills.deleteMessage", { path: s.path })}
          onCancel={() => setConfirming(false)}
          onConfirm={() => {
            setConfirming(false);
            onDelete();
          }}
        />
      )}
    </>
  );
}

export function SkillsPage() {
  const t = useT();
  // 项目级技能靠会话 cwd 定位（`<cwd>/.carter/skills`）。换了会话 cwd 就重拉 ——
  // 同一个设置页在两个项目里看到的技能可以不一样，这是设计如此。
  const cwd = useStore((s) => s.cwd);
  const state = useAsync(() => listSkills(cwd || null), [cwd]);
  // 新建技能的落点：用户目录恒在；有项目根时多一个「本项目」。列表还没回来时
  // 只有一个空选项 —— 编辑器里那个选择器只在 `targets.length > 1` 时出现。
  const targets = (() => {
    const roots = state.data?.roots ?? [];
    const local = roots.find((r) => r.source === "local");
    const project = roots.find((r) => r.source === "project");
    return [
      local && { path: local.path, label: t("skills.userDir") },
      project && { path: project.path, label: t("skills.thisProject") },
    ].filter((x): x is { path: string; label: string } => x !== undefined);
  })();
  const [editing, setEditing] = useState<SkillRow | null | undefined>(undefined);
  const [busy, setBusy] = useState(false);
  const setNotice = useStore((s) => s.setNotice);
  const setSettings = useStore((s) => s.setSettings);

  /** 写操作统一走这里：期间冻结路径区块，成功后就地重拉列表。 */
  // biome-ignore lint/suspicious/noConfusingVoidType: 有的写操作只返回 Promise<void>，这里要同时接住两种
  async function run(fn: () => Promise<AppSettings | void>) {
    setBusy(true);
    try {
      const next = await fn();
      // 后端回传了新的设置就对齐 store。它是 `set_app_settings`（**整体覆盖写入**）
      // 的来源，不同步的话，下一次在「外观」页改主题会把刚加的扫描路径、
      // 刚忽略的技能一起抹掉。
      if (next) setSettings(next);
      state.reload();
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(false);
    }
  }

  /**
   * 已忽略的技能在「已忽略」那一行上点一下就是恢复 —— 传的是技能名，不是路径。
   * `source = null`：那个名字可能已经没有对应的行了（目录被删了），没有来源可给。
   */
  function unignore(name: string) {
    void run(() => toggleSkill(name, true, null, cwd || null));
  }

  return (
    <>
      <div className="mb-4 flex items-center gap-2">
        <PageTitle id="skills" fallback="技能" className="mb-4" />
        <Button variant="primary" size="sm" className="ml-auto" onClick={() => setEditing(null)}>
          <Plus size={13} />
          {t("skills.new")}
        </Button>
      </div>

      <PageIntro>{t("skills.intro")}</PageIntro>

      <AsyncBody state={state} empty={t("skills.empty")}>
        {(listing: SkillListing) => {
          const rootsOf = (kind: SkillRootKind) => listing.roots.filter((r) => r.source === kind);
          const externalRoots = rootsOf("external");
          // 分组顺序 = 优先级：项目 → 用户 → 外部。它是**读出来**的，不是这里另排的。
          const groups = [
            ...rootsOf("project").map((r) => ({
              title: t("skills.projectGroup", { path: r.path }),
              items: listing.skills.filter((s) => s.scope === "project"),
            })),
            {
              title: t("skills.userDir"),
              items: listing.skills.filter((s) => s.scope === "local"),
            },
            ...externalRoots.map((r) => ({
              title: r.path,
              items: listing.skills.filter((s) => s.scope === "external" && s.source === r.path),
            })),
          ].filter((g) => g.items.length > 0);

          return (
            <>
              <div className="mb-4">
                <Card className="flex items-center gap-3">
                  <div className="min-w-0 flex-1">
                    <div className="text-sm text-ink">{t("skills.global")}</div>
                    <div className="text-[11px] text-dim">{t("skills.globalHint")}</div>
                  </div>
                  <Switch
                    checked={listing.globally_enabled}
                    label={t("skills.global")}
                    onChange={(v) => void run(() => setSkillsEnabled(v).then(() => void 0))}
                  />
                </Card>
                {!listing.globally_enabled && (
                  <div className="mt-2">
                    <Banner kind="warn">{t("skills.globalOff")}</Banner>
                  </div>
                )}
              </div>

              <div className="mb-4">
                <ScanRootsCard
                  listing={listing}
                  busy={busy}
                  onAdd={(p) =>
                    void run(() =>
                      addSkillRoot(p).then((s) => {
                        toastOk(t("skills.addedToast", { path: p }));
                        return s;
                      }),
                    )
                  }
                  onRemove={(p) =>
                    void run(() =>
                      removeSkillRoot(p).then((s) => {
                        toastOk(t("skills.removedToast", { path: p }));
                        return s;
                      }),
                    )
                  }
                  onUnignore={(n) => unignore(n)}
                />
              </div>

              <div className="mb-2 text-[11px] leading-relaxed text-dim">
                {t("skills.toggleHint")}
              </div>

              {groups.map((g) => (
                <div key={g.title} className="mb-4">
                  <div className="mono mb-2 truncate text-[10px] text-dim" title={g.title}>
                    {g.title}
                  </div>
                  <div className="space-y-2">
                    {g.items.map((s) => (
                      <SkillCard
                        key={`${s.source}/${s.name}`}
                        s={s}
                        onEdit={() => setEditing(s)}
                        onToggle={(v) =>
                          void run(() => toggleSkill(s.name, v, s.source, cwd || null))
                        }
                        onDelete={() =>
                          void run(() =>
                            deleteSkill(s.name, s.source, cwd || null).then(() => {
                              toastOk(t("skills.deletedToast", { name: s.name }));
                            }),
                          )
                        }
                      />
                    ))}
                  </div>
                </div>
              ))}

              {listing.skills.length === 0 && (
                <div className="text-[11px] text-dim">
                  {externalRoots.length === 0 ? t("skills.noneYet") : t("skills.rootsWithoutSkill")}
                </div>
              )}
            </>
          );
        }}
      </AsyncBody>

      {editing !== undefined && (
        <SkillEditor
          editing={editing}
          targets={targets}
          cwd={cwd || null}
          onClose={(changed) => {
            setEditing(undefined);
            if (changed) state.reload();
            else setNotice(null);
          }}
        />
      )}
    </>
  );
}
