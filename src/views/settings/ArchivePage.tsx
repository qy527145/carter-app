// 个人档案：按领域分目录、一篇一个主题的 Markdown 记忆。
//
// 为什么不和「日记」放一页：日记是原料（按天、只追加），档案是成品（按领域成篇、
// 以后每轮注入）。混在一起会让人分不清哪一份能改、哪一份会被用到。
//
// 这里只读。「整理记忆」是手动触发一次：把上次整理之后的新日记并进来。自动整理
// 在日记写完（跨天 / 启动补写）后跑，手动只是让它现在就跑。
//
// 排版：领域 → 文章两级。文章正文按 Markdown 渲染（复用对话里的 `.carter-md`），
// 不显示原文里的 `# 标题` —— 标题已经在上面那一行了，重复一遍只会让人以为读错了。

import {
  Briefcase,
  ChevronRight,
  FileText,
  History,
  MessageSquare,
  RefreshCw,
  SlidersHorizontal,
  Sparkles,
  UserRound,
} from "lucide-react";
import { type ComponentType, useEffect, useRef, useState } from "react";
import { MarkdownBlock } from "../../components/Markdown";
import { Button, IconButton } from "../../components/ui/Button";
import { ConfirmDialog, Loading, Modal, Section } from "../../components/ui/Panel";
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

/** 每个领域一个图标与一档浅色，靠颜色一眼分开四个目录。 */
const TONE: Record<string, { icon: ComponentType<{ size?: number }>; cls: string }> = {
  profile: { icon: UserRound, cls: "bg-tone-blue-soft text-tone-blue" },
  preferences: { icon: SlidersHorizontal, cls: "bg-tone-violet-soft text-tone-violet" },
  feedback: { icon: MessageSquare, cls: "bg-tone-orange-soft text-tone-orange" },
  work: { icon: Briefcase, cls: "bg-tone-green-soft text-tone-green" },
};

const fmt = (n: number) => new Intl.NumberFormat().format(n);

/** 去掉正文开头的 `# 标题`：文章标题已经画在行上了，正文里再来一次是重复。 */
function stripTitle(text: string): string {
  return text.replace(/^\s*#\s+[^\n]*\n+/, "").trim();
}

export function ArchivePage() {
  const t = useT();
  const [domains, setDomains] = useState<MemoryDomain[] | null>(null);
  const [progress, setProgress] = useState<MemoryProgress | null>(null);
  const [openDir, setOpenDir] = useState<string | null>(null);
  const [openDoc, setOpenDoc] = useState<string | null>(null);
  const [body, setBody] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [bootOpen, setBootOpen] = useState(false);
  // 连点两篇时，先发出去的那次读取可能后回来 —— 只认最后一次点击。
  const want = useRef<string | null>(null);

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
      want.current = null;
      setOpenDoc(null);
      setBody(null);
      return;
    }
    want.current = key;
    setOpenDoc(key);
    setBody(null);
    readMemoryFile(dir, file)
      .then((text) => {
        if (want.current === key) setBody(text);
      })
      .catch((e) => {
        if (want.current !== key) return;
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

  // 正在读的那篇：弹窗要标题和路径，从已经拿到的目录里找，不再多读一次。
  const openDocMeta = (() => {
    if (!openDoc) return null;
    for (const d of domains) {
      const doc = d.docs.find((x) => `${d.dir}/${x.file}` === openDoc);
      if (doc) return { domain: d, doc };
    }
    return null;
  })();

  const closeDoc = () => {
    want.current = null;
    setOpenDoc(null);
    setBody(null);
  };

  const totalDocs = domains.reduce((n, d) => n + d.docs.length, 0);

  return (
    <Section
      title={t("archive.title")}
      action={
        <div className="flex items-center gap-1">
          <IconButton
            title={t("common.refresh")}
            aria-label={t("common.refresh")}
            onClick={() => void load()}
          >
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
      <p className="mb-3 max-w-[56ch] text-pretty text-[12px] leading-relaxed text-dim">
        {t("archive.intro")}
      </p>
      <div className="mb-4 flex flex-wrap items-center gap-2 text-[10px] text-dim">
        <span className="inline-flex items-center gap-1.5 rounded-full bg-card px-2.5 py-1 tabular-nums">
          <span
            className={`size-1.5 rounded-full ${
              progress?.last_day ? "bg-tone-green" : "bg-dim/40"
            }`}
          />
          {progress?.last_day
            ? t("archive.progress", { day: progress.last_day })
            : t("archive.noProgress")}
        </span>
        {totalDocs > 0 && (
          <span className="tabular-nums text-dim/70">{t("archive.docs", { n: totalDocs })}</span>
        )}
      </div>

      {totalDocs === 0 ? (
        <div className="rounded-xl bg-card px-6 py-10 text-center">
          <p className="text-pretty text-[12px] leading-relaxed text-dim">
            {t("archive.nothingYet")}
          </p>
          <Button size="sm" className="mt-3" onClick={openBootstrap}>
            <History size={12} />
            {t("archive.bootstrap")}
          </Button>
        </div>
      ) : (
        <div className="space-y-1">
          {domains.map((d) => {
            const tone = TONE[d.dir] ?? TONE.profile;
            const Icon = tone.icon;
            const expanded = openDir === d.dir;
            return (
              <div key={d.dir} className="overflow-hidden rounded-xl bg-card">
                <button
                  type="button"
                  aria-expanded={expanded}
                  onClick={() => toggleDir(d.dir)}
                  className="flex w-full items-start gap-3 px-4 py-3 text-left outline-none hover:bg-ink/[0.03] focus-visible:ring-2 focus-visible:ring-edge-strong"
                >
                  <span
                    className={`mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg ${tone.cls}`}
                  >
                    <Icon size={14} />
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="flex items-baseline gap-2">
                      <span className="text-[13px] font-medium text-ink">{d.title}</span>
                      <span className="text-[10px] text-dim/70">{d.dir}/</span>
                    </span>
                    <span className="mt-0.5 block truncate text-[11px] text-dim">{d.hint}</span>
                  </span>
                  <span className="mt-1 shrink-0 text-[10px] tabular-nums text-dim">
                    {d.docs.length > 0
                      ? `${t("archive.docs", { n: d.docs.length })} · ${t("archive.chars", {
                          n: fmt(d.chars),
                        })}`
                      : t("archive.emptyDomain")}
                  </span>
                  <ChevronRight
                    size={12}
                    className={`mt-1 shrink-0 text-dim transition-transform ${
                      expanded ? "rotate-90" : ""
                    }`}
                  />
                </button>

                {expanded && (
                  <div className="border-t border-edge">
                    {d.docs.length === 0 ? (
                      <div className="px-4 py-3 pl-14 text-[11px] text-dim">
                        {t("archive.emptyFile")}
                      </div>
                    ) : (
                      d.docs.map((doc) => {
                        const key = `${d.dir}/${doc.file}`;
                        const isOpen = openDoc === key;
                        return (
                          <div key={key} className="border-b border-edge last:border-b-0">
                            <button
                              type="button"
                              aria-haspopup="dialog"
                              onClick={() => toggleDoc(d.dir, doc.file)}
                              className={`flex w-full items-start gap-2 py-2 pl-14 pr-4 text-left outline-none focus-visible:ring-2 focus-visible:ring-edge-strong ${
                                isOpen ? "bg-ink/[0.04]" : "hover:bg-ink/[0.03]"
                              }`}
                            >
                              <FileText size={11} className="mt-1 shrink-0 text-dim/70" />
                              <span className="min-w-0 flex-1">
                                <span className="flex items-baseline gap-2">
                                  <span
                                    className={`truncate text-[12px] ${
                                      isOpen ? "font-medium text-ink" : "text-ink/90"
                                    }`}
                                  >
                                    {doc.title}
                                  </span>
                                  <span className="shrink-0 text-[10px] tabular-nums text-dim/70">
                                    {t("archive.chars", { n: fmt(doc.chars) })}
                                  </span>
                                </span>
                                {doc.preview && (
                                  <span className="mt-0.5 block truncate text-[11px] text-dim/80">
                                    {doc.preview}
                                  </span>
                                )}
                              </span>
                              <ChevronRight
                                size={11}
                                className={`mt-1 shrink-0 text-dim transition-transform ${
                                  isOpen ? "rotate-90" : ""
                                }`}
                              />
                            </button>
                          </div>
                        );
                      })
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}

      <p className="mt-6 max-w-[56ch] text-pretty text-[11px] leading-relaxed text-dim">
        {t("archive.footer")}
      </p>

      {/* 正文放进弹窗读，不在列表里就地展开：档案是成篇的文章，挤在行下面
          一层层缩进的容器里，右侧只剩二十来个字的位置，表格和代码全被压扁。 */}
      {openDocMeta && (
        <Modal title={openDocMeta.doc.title} onClose={closeDoc} width={780}>
          <div className="mx-auto max-w-[46em] pb-2">
            <div className="mb-4 flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-dim">
              <span className="mono">
                {openDocMeta.domain.dir}/{openDocMeta.doc.file}
              </span>
              <span className="tabular-nums">
                {t("archive.chars", { n: fmt(openDocMeta.doc.chars) })}
              </span>
            </div>
            {body === null ? (
              <div
                className="space-y-2.5 motion-safe:animate-pulse"
                aria-label={t("archive.reading")}
              >
                <div className="h-3.5 w-1/3 rounded bg-ink/10" />
                <div className="h-3 w-full rounded bg-ink/[0.06]" />
                <div className="h-3 w-11/12 rounded bg-ink/[0.06]" />
                <div className="h-3 w-5/6 rounded bg-ink/[0.06]" />
              </div>
            ) : stripTitle(body) === "" ? (
              <span className="text-[12px] text-dim">{t("archive.emptyFile")}</span>
            ) : (
              <MarkdownBlock text={stripTitle(body)} />
            )}
          </div>
        </Modal>
      )}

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
