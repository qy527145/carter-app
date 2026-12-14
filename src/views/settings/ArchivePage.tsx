// 个人档案：按领域分目录、一篇一个主题的 Markdown 记忆。
//
// 为什么不和「日记」放一页：日记是原料（按天、只追加），档案是成品（按领域成篇、
// 以后每轮注入）。混在一起会让人分不清哪一份能改、哪一份会被用到。
//
// 这里只读。「整理记忆」是手动触发一次：把上次整理之后的新日记并进来。自动整理
// 在日记写完（跨天 / 启动补写）后跑，手动只是让它现在就跑。

import { ChevronRight, FileText, History, RefreshCw, Sparkles } from "lucide-react";
import { useEffect, useState } from "react";
import { Button, IconButton } from "../../components/ui/Button";
import { ConfirmDialog, Loading, Section } from "../../components/ui/Panel";
import {
  bootstrapMemory,
  consolidateMemory,
  listMemoryFiles,
  type MemoryDomain,
  type MemoryProgress,
  memoryProgress,
  readMemoryFile,
} from "../../lib/api";
import { useT } from "../../lib/i18n";
import { openSession } from "../../lib/sessionOps";
import { toastError, toastOk } from "../../lib/toast";

export function ArchivePage() {
  const t = useT();
  const [domains, setDomains] = useState<MemoryDomain[] | null>(null);
  const [progress, setProgress] = useState<MemoryProgress | null>(null);
  const [openDir, setOpenDir] = useState<string | null>(null);
  const [openDoc, setOpenDoc] = useState<string | null>(null);
  const [body, setBody] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [bootOpen, setBootOpen] = useState(false);

  const load = async () => {
    try {
      const [f, p] = await Promise.all([listMemoryFiles(), memoryProgress()]);
      setDomains(f);
      setProgress(p);
    } catch (e) {
      toastError(e);
      setDomains([]);
    }
  };

  useEffect(() => {
    void load();
  }, []);

  const toggleDir = (dir: string) => {
    if (openDir === dir) {
      setOpenDir(null);
      setOpenDoc(null);
      setBody(null);
      return;
    }
    setOpenDir(dir);
    setOpenDoc(null);
    setBody(null);
  };

  const toggleDoc = (dir: string, file: string) => {
    const key = `${dir}/${file}`;
    if (openDoc === key) {
      setOpenDoc(null);
      setBody(null);
      return;
    }
    setOpenDoc(key);
    setBody(null);
    readMemoryFile(dir, file)
      .then(setBody)
      .catch((e) => {
        toastError(e);
        setBody(null);
      });
  };

  const consolidate = async () => {
    setBusy(true);
    try {
      const id = await consolidateMemory();
      if (!id) {
        toastOk(t("archive.nothingNew"));
      } else {
        toastOk(t("archive.consolidateStarted"));
        openSession(id);
      }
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
      const id = await bootstrapMemory();
      toastOk(t("archive.bootstrapStarted"));
      openSession(id);
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(false);
    }
  };

  const openBootstrap = () => {
    // 已经有内容时先问一句：初始化会用历史重新写一遍，用户该知道。
    if ((domains ?? []).some((d) => d.docs.length > 0)) setBootOpen(true);
    else void bootstrap();
  };

  if (!domains) return <Loading />;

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
        {domains.map((d) => (
          <div key={d.dir} className="overflow-hidden rounded-lg bg-card">
            <button
              type="button"
              onClick={() => toggleDir(d.dir)}
              className="flex w-full items-start gap-3 px-3 py-2 text-left hover:bg-hover"
            >
              <div className="min-w-0 flex-1">
                <div className="flex items-baseline gap-2">
                  <span className="text-[12px] font-medium">{d.title}</span>
                  <span className="text-[10px] text-dim">{d.dir}/</span>
                </div>
                <div className="truncate text-[11px] text-dim">{d.hint}</div>
              </div>
              <span className="mt-0.5 shrink-0 text-[10px] tabular-nums text-dim">
                {d.docs.length > 0
                  ? `${t("archive.docs", { n: d.docs.length })} · ${t("archive.chars", { n: d.chars })}`
                  : t("archive.emptyDomain")}
              </span>
              <ChevronRight
                size={12}
                className={`mt-1 shrink-0 text-dim transition-transform ${
                  openDir === d.dir ? "rotate-90" : ""
                }`}
              />
            </button>
            {openDir === d.dir && (
              <div className="border-t border-edge">
                {d.docs.length === 0 ? (
                  <div className="px-3 py-2 text-[11px] text-dim">{t("archive.emptyFile")}</div>
                ) : (
                  d.docs.map((doc) => {
                    const key = `${d.dir}/${doc.file}`;
                    const isOpen = openDoc === key;
                    return (
                      <div key={key} className="border-b border-edge last:border-b-0">
                        <button
                          type="button"
                          onClick={() => toggleDoc(d.dir, doc.file)}
                          className="flex w-full items-start gap-2 px-3 py-1.5 text-left hover:bg-hover"
                        >
                          <FileText size={11} className="mt-0.5 shrink-0 text-dim" />
                          <div className="min-w-0 flex-1">
                            <div className="truncate text-[11px] text-ink">{doc.title}</div>
                            {doc.preview && (
                              <div className="truncate text-[10px] text-dim">{doc.preview}</div>
                            )}
                          </div>
                          <span className="mt-0.5 shrink-0 text-[10px] tabular-nums text-dim">
                            {t("archive.chars", { n: doc.chars })}
                          </span>
                          <ChevronRight
                            size={11}
                            className={`mt-0.5 shrink-0 text-dim transition-transform ${
                              isOpen ? "rotate-90" : ""
                            }`}
                          />
                        </button>
                        {isOpen && (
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
                    );
                  })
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
