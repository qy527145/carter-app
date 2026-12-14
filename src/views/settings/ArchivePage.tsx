// 个人档案：从日记里整理出来的四个领域文件。
//
// 为什么不和「日记」放一页：日记是原料（按天、只追加），档案是成品（按领域、
// 有出处、以后每轮注入）。混在一起会让人分不清哪一份能改、哪一份会被用到。
//
// 这里只读。「整理记忆」是手动触发一次：把上次整理之后的新日记并进来。自动整理
// 在日记写完（跨天 / 启动补写）后跑，手动只是让它现在就跑。

import { ChevronRight, History, RefreshCw, Sparkles } from "lucide-react";
import { useEffect, useState } from "react";
import { Button, IconButton } from "../../components/ui/Button";
import { ConfirmDialog, Loading, Section } from "../../components/ui/Panel";
import {
  bootstrapMemory,
  consolidateMemory,
  listMemoryFiles,
  type MemoryFile,
  type MemoryProgress,
  memoryProgress,
  readMemoryFile,
} from "../../lib/api";
import { useT } from "../../lib/i18n";
import { toastError, toastOk } from "../../lib/toast";

export function ArchivePage() {
  const t = useT();
  const [files, setFiles] = useState<MemoryFile[] | null>(null);
  const [progress, setProgress] = useState<MemoryProgress | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [body, setBody] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [bootOpen, setBootOpen] = useState(false);

  const load = async () => {
    try {
      const [f, p] = await Promise.all([listMemoryFiles(), memoryProgress()]);
      setFiles(f);
      setProgress(p);
    } catch (e) {
      toastError(e);
      setFiles([]);
    }
  };

  useEffect(() => {
    void load();
  }, []);

  const toggle = (name: string) => {
    if (open === name) {
      setOpen(null);
      setBody(null);
      return;
    }
    setOpen(name);
    setBody(null);
    readMemoryFile(name)
      .then(setBody)
      .catch((e) => {
        toastError(e);
        setBody(null);
      });
  };

  const consolidate = async () => {
    setBusy(true);
    try {
      const s = await consolidateMemory();
      if (s.days.length === 0) {
        toastOk(t("archive.nothingNew"));
      } else {
        toastOk(
          t("archive.done", {
            days: s.days.length,
            lines: s.files.reduce((n, f) => n + f.lines, 0),
          }),
        );
      }
      setOpen(null);
      setBody(null);
      await load();
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(false);
    }
  };

  const bootstrap = async () => {
    setBootOpen(false);
    setBusy(true);
    try {
      const s = await bootstrapMemory();
      toastOk(
        t("archive.bootstrapDone", {
          lines: s.files.reduce((n, f) => n + f.lines, 0),
        }),
      );
      setOpen(null);
      setBody(null);
      await load();
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(false);
    }
  };

  const openBootstrap = () => {
    // 已经有内容时先问一句：初始化会用历史重新写一遍，虽然会备份，但用户该知道。
    if ((files ?? []).some((f) => f.lines > 0)) setBootOpen(true);
    else void bootstrap();
  };

  if (!files) return <Loading />;

  return (
    <Section
      title={t("archive.title")}
      action={
        <div className="flex items-center gap-1">
          <IconButton title={t("common.refresh")} onClick={() => void load()}>
            <RefreshCw size={12} />
          </IconButton>
          <Button size="sm" disabled={busy} onClick={openBootstrap}>
            <History size={12} />
            {t("archive.bootstrap")}
          </Button>
          <Button size="sm" disabled={busy} onClick={() => void consolidate()}>
            <Sparkles size={12} />
            {busy ? t("archive.consolidating") : t("archive.consolidate")}
          </Button>
        </div>
      }
    >
      <p className="mb-2 max-w-xl text-[12px] leading-relaxed text-dim">{t("archive.intro")}</p>
      <p className="mb-4 text-[11px] tabular-nums text-dim">
        {progress?.last_day
          ? t("archive.progress", { day: progress.last_day })
          : t("archive.noProgress")}
      </p>

      <div className="space-y-1">
        {files.map((f) => (
          <div key={f.file} className="overflow-hidden rounded-lg bg-card">
            <button
              type="button"
              onClick={() => toggle(f.file)}
              className="flex w-full items-start gap-3 px-3 py-2 text-left hover:bg-hover"
            >
              <div className="min-w-0 flex-1">
                <div className="flex items-baseline gap-2">
                  <span className="text-[12px] font-medium">{f.title}</span>
                  <span className="text-[10px] text-dim">{f.file}</span>
                </div>
                <div className="truncate text-[11px] text-dim">{f.hint}</div>
                {f.lines > 0 && (
                  <div className="mt-0.5 truncate text-[11px] text-ink/80">{f.preview}</div>
                )}
              </div>
              <span className="mt-0.5 shrink-0 text-[10px] tabular-nums text-dim">
                {t("archive.lines", { n: f.lines })}
              </span>
              <ChevronRight
                size={12}
                className={`mt-1 shrink-0 text-dim transition-transform ${
                  open === f.file ? "rotate-90" : ""
                }`}
              />
            </button>
            {open === f.file && (
              <div className="border-t border-edge px-3 py-2">
                {body === null ? (
                  <span className="text-[11px] text-dim">{t("archive.reading")}</span>
                ) : body.trim() === "" ? (
                  <span className="text-[11px] text-dim">{t("archive.emptyFile")}</span>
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

      <p className="mt-6 text-[11px] leading-relaxed text-dim">{t("archive.footer")}</p>

      {bootOpen && (
        <ConfirmDialog
          title={t("archive.bootstrapTitle")}
          message={t("archive.bootstrapMessage")}
          confirmLabel={t("archive.bootstrap")}
          busy={busy}
          onConfirm={() => void bootstrap()}
          onCancel={() => setBootOpen(false)}
        />
      )}
    </Section>
  );
}
