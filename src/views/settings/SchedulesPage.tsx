// 定时任务页：增删改查这张表。
//
// 与「对话里建」是同一个数据源（`~/.carter-app/schedules.json`）：模型调
// `schedule` 工具写进去的，刷新一下就在这页出现；这页改的，模型下一轮 `list`
// 也能看到。两边共用 `ScheduleStore`，没有第二份真相。
//
// ## 为什么一次性任务跑完不能直接拨回来
//
// 跑完的一次性任务 `enabled = false`，但 `at_ms` 还是那个过去的时间。
// 后端 `set_enabled` 重算下一次时对 `Once` 就是把 `at_ms` 原样写回 ——
// 于是一打开就会立刻再跑一遍。所以这类任务的开关在界面上是禁用的，
// 要重新用只能编辑时间（`save_schedule` 也会拒绝过去的一次性时间）。
//
// ## 为什么时间是本机时间的字符串
//
// 与 `schedule` 工具一致：界面上给人看的、给人改的都该是「2026-11-01 09:00」
// 这种本机时间。存盘用 epoch 毫秒，跨时区/夏令时由 `Date` 与后端的
// `chrono::Local` 各自算，不在这里抠。

import { Clock, Pencil, Play, Plus, Trash } from "lucide-react";
import { useState } from "react";
import { Button, IconButton } from "../../components/ui/Button";
import { Field, Input, Segmented, Switch, Textarea } from "../../components/ui/Input";
import { Badge, Banner, Card, ConfirmDialog, Modal } from "../../components/ui/Panel";
import { Select } from "../../components/ui/Select";
import {
  deleteSchedule,
  listSchedules,
  runSchedule,
  type Schedule,
  type ScheduleKind,
  saveSchedule,
  toggleSchedule,
} from "../../lib/api";
import { fullTime, relTime } from "../../lib/format";
import { useT } from "../../lib/i18n";
import { useModelCatalog } from "../../lib/modelLabel";
import { openSession } from "../../lib/sessionOps";
import { toastError, toastOk } from "../../lib/toast";
import { useAsync } from "../../lib/useAsync";
import { useStore } from "../../store";
import { AsyncBody, PageIntro, PageTitle } from "./AsyncBody";

type Mode = "once" | "interval" | "daily" | "weekly" | "weekdays";

const WEEKDAYS = [
  "sch.weekday.0",
  "sch.weekday.1",
  "sch.weekday.2",
  "sch.weekday.3",
  "sch.weekday.4",
  "sch.weekday.5",
  "sch.weekday.6",
];

const pad = (n: number) => String(n).padStart(2, "0");

/** `YYYY-MM-DD HH:MM`，与后端 `schedules::fmt_local` 一个写法。 */
function fmtLocal(ms: number): string {
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return "—";
  return (
    `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ` +
    `${pad(d.getHours())}:${pad(d.getMinutes())}`
  );
}

/** `<input type="datetime-local">` 要的值：没有秒、没有时区。 */
function toInput(ms: number): string {
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return "";
  return (
    `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T` +
    `${pad(d.getHours())}:${pad(d.getMinutes())}`
  );
}

/** 镜像后端 `ScheduleKind::label()`。两处算法一致，改一处要改另一处。 */
function kindLabel(
  kind: ScheduleKind,
  t: (key: string, vars?: Record<string, string | number>) => string,
): string {
  switch (kind.kind) {
    case "once":
      return t("sch.onceAt", { time: fmtLocal(kind.at_ms) });
    case "interval": {
      const m = kind.every_minutes;
      if (m % (24 * 60) === 0) return t("sch.everyDays", { n: m / (24 * 60) });
      if (m % 60 === 0) return t("sch.everyHours", { n: m / 60 });
      return t("sch.everyMinutes", { n: m });
    }
    case "daily":
      return t("sch.dailyAt", { time: `${pad(kind.hour)}:${pad(kind.minute)}` });
    case "weekly":
      return t("sch.weeklyAt", {
        day: t(WEEKDAYS[kind.weekday] ?? WEEKDAYS[0]),
        time: `${pad(kind.hour)}:${pad(kind.minute)}`,
      });
    case "weekdays":
      return t("sch.weekdaysAt", { time: `${pad(kind.hour)}:${pad(kind.minute)}` });
  }
}

/** 一次性任务跑过之后就没法再用了 —— 时间是过去的，拨开就会立刻重跑。 */
function isSpent(s: Schedule): boolean {
  return s.kind.kind === "once" && !s.enabled && s.kind.at_ms <= Date.now();
}

type Draft = {
  id: string;
  name: string;
  prompt: string;
  mode: Mode;
  atLocal: string;
  everyMinutes: string;
  dailyTime: string;
  /** `weekly` 用：0 = 周一 … 6 = 周日。 */
  weekday: number;
  cwd: string;
  /** 空串 = 用默认模型。 */
  model: string;
  enabled: boolean;
};

function draftOf(s: Schedule | null): Draft {
  if (!s) {
    // 新建：默认「明天这时候」，比空着好改。
    const tomorrow = Date.now() + 24 * 60 * 60 * 1000;
    return {
      id: `sch_${crypto.randomUUID()}`,
      name: "",
      prompt: "",
      mode: "daily",
      atLocal: toInput(tomorrow),
      everyMinutes: "60",
      dailyTime: "09:00",
      weekday: 0,
      cwd: useStore.getState().cwd,
      model: "",
      enabled: true,
    };
  }
  const k = s.kind;
  const clock =
    k.kind === "daily" || k.kind === "weekly" || k.kind === "weekdays"
      ? `${pad(k.hour)}:${pad(k.minute)}`
      : "09:00";
  return {
    id: s.id,
    name: s.name,
    prompt: s.prompt,
    mode: k.kind,
    atLocal: toInput(k.kind === "once" ? k.at_ms : Date.now() + 24 * 60 * 60 * 1000),
    everyMinutes: String(k.kind === "interval" ? k.every_minutes : 60),
    dailyTime: clock,
    weekday: k.kind === "weekly" ? k.weekday : 0,
    cwd: s.cwd,
    model: s.model ?? "",
    // 过期的一次性任务只能靠改时间重新用（见文件头），改了时间就是想让它再跑。
    enabled: isSpent(s) ? true : s.enabled,
  };
}

function ScheduleEditor({
  editing,
  onClose,
}: {
  editing: Schedule | null;
  onClose: (changed: boolean) => void;
}) {
  const t = useT();
  const [d, setD] = useState<Draft>(() => draftOf(editing));
  const [saving, setSaving] = useState(false);
  const models = useModelCatalog();

  const set = <K extends keyof Draft>(k: K, v: Draft[K]) => setD((prev) => ({ ...prev, [k]: v }));

  // 客户端先挡一遍明显不对的输入。真正的校验在后端 —— 这里只是为了不让用户
  // 填完再吃一个错，两边的规则仍需保持一致。
  const everyMinutes = Number(d.everyMinutes);
  const daily = /^(\d{1,2}):(\d{2})$/.exec(d.dailyTime);
  const atMs = d.atLocal ? new Date(d.atLocal).getTime() : NaN;

  const kindOk =
    d.mode === "once"
      ? !Number.isNaN(atMs) && atMs > Date.now()
      : d.mode === "interval"
        ? Number.isInteger(everyMinutes) && everyMinutes >= 1 && everyMinutes <= 30 * 24 * 60
        : daily !== null &&
          Number(daily[1]) <= 23 &&
          Number(daily[2]) <= 59 &&
          (d.mode !== "weekly" || (d.weekday >= 0 && d.weekday <= 6));

  const valid = d.name.trim() !== "" && d.prompt.trim() !== "" && d.cwd.trim() !== "" && kindOk;

  async function submit() {
    const kind: ScheduleKind =
      d.mode === "once"
        ? { kind: "once", at_ms: atMs }
        : d.mode === "interval"
          ? { kind: "interval", every_minutes: everyMinutes }
          : d.mode === "weekly"
            ? {
                kind: "weekly",
                weekday: d.weekday,
                hour: Number(daily?.[1] ?? 0),
                minute: Number(daily?.[2] ?? 0),
              }
            : d.mode === "weekdays"
              ? {
                  kind: "weekdays",
                  hour: Number(daily?.[1] ?? 0),
                  minute: Number(daily?.[2] ?? 0),
                }
              : { kind: "daily", hour: Number(daily?.[1] ?? 0), minute: Number(daily?.[2] ?? 0) };

    const next: Schedule = {
      id: d.id,
      name: d.name.trim(),
      prompt: d.prompt.trim(),
      kind,
      cwd: d.cwd.trim(),
      model: d.model || null,
      enabled: d.enabled,
      // 这几个后端自己维护；新建时给个占位，后端会按 kind 重算 next_at。
      created_at: editing?.created_at ?? Date.now(),
      next_at: editing?.next_at ?? 0,
      last_fired_at: editing?.last_fired_at ?? null,
      last_session_id: editing?.last_session_id ?? null,
      runs: editing?.runs ?? 0,
      last_error: editing?.last_error ?? null,
    };

    setSaving(true);
    try {
      await saveSchedule(next);
      onClose(true);
    } catch (e) {
      toastError(e);
    } finally {
      setSaving(false);
    }
  }

  return (
    <Modal
      title={editing ? t("sch.editTitle", { name: editing.name }) : t("sch.new")}
      onClose={() => onClose(false)}
      width={560}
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
      <Field label={t("sch.name")} hint={t("sch.nameHint")}>
        <Input
          value={d.name}
          onChange={(e) => set("name", e.target.value)}
          placeholder={t("sch.namePlaceholder")}
        />
      </Field>

      <Field label={t("sch.prompt")} hint={t("sch.promptHint")}>
        <Textarea
          rows={4}
          value={d.prompt}
          onChange={(e) => set("prompt", e.target.value)}
          placeholder={t("sch.promptPlaceholder")}
        />
      </Field>

      <Field label={t("sch.cadence")}>
        <Segmented<Mode>
          value={d.mode}
          onChange={(m) => set("mode", m)}
          options={[
            { id: "once", label: t("sch.mode.once") },
            { id: "interval", label: t("sch.mode.interval") },
            { id: "daily", label: t("sch.mode.daily") },
            { id: "weekly", label: t("sch.mode.weekly") },
            { id: "weekdays", label: t("sch.mode.weekdays") },
          ]}
        />
      </Field>

      {d.mode === "weekly" && (
        <Field label={t("sch.weekday")} hint={t("sch.weekdayHint")}>
          <Select
            value={String(d.weekday)}
            onChange={(v) => set("weekday", Number(v))}
            options={WEEKDAYS.map((key, i) => ({ value: String(i), label: t(key) }))}
          />
        </Field>
      )}

      {d.mode === "once" && (
        <Field label={t("sch.atTime")} hint={t("sch.atTimeHint")}>
          <Input
            type="datetime-local"
            value={d.atLocal}
            onChange={(e) => set("atLocal", e.target.value)}
          />
        </Field>
      )}

      {d.mode === "interval" && (
        <Field label={t("sch.everyMinutesField")} hint={t("sch.everyMinutesHint")}>
          <Input
            type="number"
            min={1}
            max={30 * 24 * 60}
            value={d.everyMinutes}
            onChange={(e) => set("everyMinutes", e.target.value)}
          />
        </Field>
      )}

      {(d.mode === "daily" || d.mode === "weekly" || d.mode === "weekdays") && (
        <Field label={t("sch.timeOfDay")} hint={t("sch.clockHint")}>
          <Input
            type="time"
            value={d.dailyTime}
            onChange={(e) => set("dailyTime", e.target.value)}
          />
        </Field>
      )}

      <Field label={t("sch.cwd")} hint={t("sch.cwdHint")}>
        <Input
          mono
          value={d.cwd}
          onChange={(e) => set("cwd", e.target.value)}
          placeholder="C:\work\proj"
        />
      </Field>

      <Field label={t("sch.model")} hint={t("sch.modelHint")}>
        <Select
          value={d.model}
          onChange={(v) => set("model", v)}
          options={[
            { value: "", label: t("sch.defaultModel") },
            ...models.map((m) => ({ value: m.reference, label: m.label ?? m.reference })),
          ]}
        />
      </Field>

      <label className="mb-2 flex items-center gap-2 text-xs text-dim">
        <input
          type="checkbox"
          checked={d.enabled}
          onChange={(e) => set("enabled", e.target.checked)}
          className="h-3.5 w-3.5 accent-[var(--accent)]"
        />
        {t("sch.enableNow")}
      </label>

      <Banner kind="info">{t("sch.newConversation")}</Banner>
    </Modal>
  );
}

export function SchedulesPage() {
  const t = useT();
  const state = useAsync(listSchedules, []);
  const [editing, setEditing] = useState<Schedule | null | undefined>(undefined);
  const [confirming, setConfirming] = useState<Schedule | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const run = (s: Schedule) => {
    setBusy(s.id);
    runSchedule(s.id)
      .then(() => {
        toastOk(t("sch.openedToast", { name: s.name }));
        state.reload();
      })
      .catch(toastError)
      .finally(() => setBusy(null));
  };

  return (
    <>
      <div className="mb-4 flex items-center gap-2">
        <PageTitle id="schedules" fallback="定时任务" className="mb-4" />
        <Button variant="primary" size="sm" className="ml-auto" onClick={() => setEditing(null)}>
          <Plus size={13} />
          {t("sch.newTask")}
        </Button>
      </div>

      <PageIntro>{t("sch.intro")}</PageIntro>

      <div className="space-y-2">
        <AsyncBody state={state} empty={t("sch.empty")}>
          {(list: Schedule[]) => (
            <>
              {list.map((s) => {
                const spent = isSpent(s);
                return (
                  <Card key={s.id} className="space-y-1.5">
                    <div className="flex items-center gap-2">
                      <Clock size={13} className="shrink-0 text-tone-blue" />
                      <span className="truncate text-sm font-medium text-ink">{s.name}</span>
                      <Badge>{kindLabel(s.kind, t)}</Badge>
                      {spent && (
                        <Badge tone="orange">
                          {s.runs > 0 ? t("sch.spent") : t("sch.expired")}
                        </Badge>
                      )}
                      {!s.enabled && !spent && <Badge tone="orange">{t("sch.paused")}</Badge>}
                      <span className="ml-auto flex shrink-0 items-center gap-1">
                        <Switch
                          label={
                            s.enabled
                              ? t("sch.pauseLabel", { name: s.name })
                              : t("sch.enableLabel", { name: s.name })
                          }
                          checked={s.enabled}
                          disabled={busy === s.id || spent}
                          onChange={(next) => {
                            setBusy(s.id);
                            toggleSchedule(s.id, next)
                              .then(() => state.reload())
                              .catch(toastError)
                              .finally(() => setBusy(null));
                          }}
                        />
                        <IconButton
                          title={t("sch.runNow")}
                          disabled={busy === s.id}
                          onClick={() => run(s)}
                        >
                          <Play size={12} />
                        </IconButton>
                        <IconButton title={t("common.edit")} onClick={() => setEditing(s)}>
                          <Pencil size={12} />
                        </IconButton>
                        <IconButton title={t("common.delete")} onClick={() => setConfirming(s)}>
                          <Trash size={12} />
                        </IconButton>
                      </span>
                    </div>

                    <div className="truncate text-[11px] text-dim" title={s.prompt}>
                      {s.prompt}
                    </div>

                    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-dim">
                      {s.enabled && !spent && (
                        <span title={fullTime(s.next_at)}>
                          {t("sch.nextAt", { time: fmtLocal(s.next_at) })}
                        </span>
                      )}
                      {s.last_fired_at && (
                        <span title={fullTime(s.last_fired_at)}>
                          {t("sch.lastAt", { time: relTime(s.last_fired_at) })}
                        </span>
                      )}
                      {s.last_session_id && (
                        <button
                          className="text-tone-blue hover:underline"
                          onClick={() => s.last_session_id && openSession(s.last_session_id)}
                        >
                          {t("sch.openLast")}
                        </button>
                      )}
                      <span className="mono">{t("sch.ranTimes", { n: s.runs })}</span>
                      <span className="mono truncate">{s.cwd}</span>
                      {s.model && <span className="mono">{s.model}</span>}
                    </div>

                    {s.last_error && (
                      <Banner kind="error">
                        {t("sch.lastFail", { error: s.last_error })}
                        <br />
                        <span className="text-dim">{t("sch.lastFailNote")}</span>
                      </Banner>
                    )}
                  </Card>
                );
              })}
            </>
          )}
        </AsyncBody>
      </div>

      {editing !== undefined && (
        <ScheduleEditor
          editing={editing}
          onClose={(changed) => {
            setEditing(undefined);
            if (changed) state.reload();
          }}
        />
      )}

      {confirming && (
        <ConfirmDialog
          title={t("sch.deleteTitle")}
          danger
          confirmLabel={t("common.confirmDelete")}
          message={t("sch.deleteMessage", { name: confirming.name })}
          onCancel={() => setConfirming(null)}
          onConfirm={() => {
            const id = confirming.id;
            setConfirming(null);
            deleteSchedule(id)
              .then(() => {
                toastOk(t("sch.deleted"));
                state.reload();
              })
              .catch(toastError);
          }}
        />
      )}
    </>
  );
}
