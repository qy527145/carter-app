// 个人日记：按天一份，只追加。
//
// 为什么不和「记忆」放在一页：记忆是整理后的结论，日记是原料。混在一起会让人
// 以为日记也能直接改 —— 它不该被当成记忆用，改它等于改原料。
//
// 列表只带概览，正文点开再读。「现在整理」是手动触发：自动整理只在「这一天过去
// 之后」发生（跨天或下次启动），这里点一下连今天也一起整理。

import { ChevronRight, RefreshCw, Wand2 } from "lucide-react";
import { useEffect, useState } from "react";
import { Button, IconButton } from "../../components/ui/Button";
import { Loading, Section } from "../../components/ui/Panel";
import {
  type DiaryDay,
  type DiaryPending,
  diaryPending,
  listDiaries,
  readDiary,
  writeDiary,
} from "../../lib/api";
import { useT } from "../../lib/i18n";
import { toastError, toastOk } from "../../lib/toast";

export function DiaryPage() {
  const t = useT();
  const [days, setDays] = useState<DiaryDay[] | null>(null);
  const [pending, setPending] = useState<DiaryPending | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [body, setBody] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = async () => {
    try {
      const [d, p] = await Promise.all([listDiaries(), diaryPending()]);
      setDays(d);
      setPending(p);
    } catch (e) {
      toastError(e);
      setDays([]);
    }
  };

  useEffect(() => {
    void load();
  }, []);

  const toggle = (day: string) => {
    if (open === day) {
      setOpen(null);
      setBody(null);
      return;
    }
    setOpen(day);
    setBody(null);
    readDiary(day)
      .then(setBody)
      .catch((e) => {
        toastError(e);
        setBody(null);
      });
  };

  const write = async () => {
    setBusy(true);
    try {
      const n = await writeDiary();
      toastOk(n > 0 ? t("diary.wrote", { n }) : t("diary.wroteNone"));
      setOpen(null);
      setBody(null);
      await load();
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(false);
    }
  };

  if (!days) return <Loading />;

  return (
    <Section
      title={t("diary.title")}
      action={
        <div className="flex items-center gap-1">
          <IconButton title={t("common.refresh")} onClick={() => void load()}>
            <RefreshCw size={12} />
          </IconButton>
          <Button size="sm" disabled={busy} onClick={() => void write()}>
            <Wand2 size={12} />
            {busy ? t("diary.writing") : t("diary.write")}
          </Button>
        </div>
      }
    >
      <p className="mb-2 max-w-xl text-[12px] leading-relaxed text-dim">{t("diary.intro")}</p>
      <p className="mb-4 text-[11px] tabular-nums text-dim">
        {pending && pending.records > 0
          ? t("diary.pending", { n: pending.records })
          : t("diary.pendingNone")}
      </p>

      {days.length === 0 ? (
        <div className="rounded-xl bg-card px-4 py-8 text-center text-[12px] text-dim">
          {t("diary.empty")}
        </div>
      ) : (
        <div className="space-y-1">
          {days.map((d) => (
            <div key={d.day} className="overflow-hidden rounded-lg bg-card">
              <button
                type="button"
                onClick={() => toggle(d.day)}
                className="flex w-full items-center gap-3 px-3 py-2 text-left hover:bg-hover"
              >
                <span className="w-24 shrink-0 text-[12px] tabular-nums">{d.day}</span>
                <span className="min-w-0 flex-1 truncate text-[12px] text-dim">{d.preview}</span>
                <span className="shrink-0 text-[10px] tabular-nums text-dim">
                  {t("diary.lines", { n: d.lines })}
                </span>
                <ChevronRight
                  size={12}
                  className={`shrink-0 text-dim transition-transform ${
                    open === d.day ? "rotate-90" : ""
                  }`}
                />
              </button>
              {open === d.day && (
                <div className="border-t border-edge px-3 py-2">
                  {body === null ? (
                    <span className="text-[11px] text-dim">{t("diary.reading")}</span>
                  ) : (
                    <pre className="whitespace-pre-wrap break-words font-mono text-[11px] leading-relaxed text-ink">
                      {body}
                    </pre>
                  )}
                </div>
              )}
            </div>
          ))}
        </div>
      )}

      <p className="mt-6 text-[11px] leading-relaxed text-dim">{t("diary.footer")}</p>
    </Section>
  );
}
