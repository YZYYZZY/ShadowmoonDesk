import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { PreferenceControls, useI18n } from "./lib/i18n";
import { baseName, ellipsisName, isShell } from "./lib/format";

interface FsEntry {
  name: string;
  path: string;
  isDir: boolean;
  size: number;
  modified: number;
  ext: string;
}

interface DeskSettings {
  folder: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

const DEMO: FsEntry[] = [
  { name: "项目资料", path: "/demo/项目资料", isDir: true, size: 0, modified: 0, ext: "" },
  { name: "2026 Q4 规划.docx", path: "/demo/2026 Q4 规划.docx", isDir: false, size: 48213, modified: 0, ext: "docx" },
  { name: "截图 2026-11-27.png", path: "/demo/s1.png", isDir: false, size: 1834221, modified: 0, ext: "png" },
  { name: "预算表.xlsx", path: "/demo/预算表.xlsx", isDir: false, size: 92411, modified: 0, ext: "xlsx" },
  { name: "合同扫描件.pdf", path: "/demo/合同.pdf", isDir: false, size: 2341902, modified: 0, ext: "pdf" },
  { name: "安装包.exe", path: "/demo/setup.exe", isDir: false, size: 88123392, modified: 0, ext: "exe" },
  { name: "素材.zip", path: "/demo/素材.zip", isDir: false, size: 1042881, modified: 0, ext: "zip" },
  { name: "notes.md", path: "/demo/notes.md", isDir: false, size: 3201, modified: 0, ext: "md" },
];

/** 图标缓存键：目录一种，其余按扩展名（同类文件图标完全一样） */
function iconKey(it: FsEntry): string {
  return it.isDir ? "@dir" : it.ext ? `@${it.ext}` : "@file";
}

function glyphOf(it: FsEntry): string {
  if (it.isDir) return "·";
  const base = it.name.replace(/\.[^.]+$/, "");
  const m = base.match(/[A-Za-z0-9\u4e00-\u9fa5]/);
  return m ? m[0] : "?";
}

export default function App() {
  const { t, td } = useI18n();
  const demo = !isShell();

  const [folder, setFolder] = useState("");
  const [items, setItems] = useState<FsEntry[]>(demo ? DEMO : []);
  const [icons, setIcons] = useState<Record<string, string>>({});
  const [selected, setSelected] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const [toast, setToast] = useState("");

  const folderRef = useRef(folder);
  folderRef.current = folder;
  const tried = useRef<Set<string>>(new Set());

  useEffect(() => {
    if (!demo) document.body.classList.remove("demo");
    else document.body.classList.add("demo");
  }, [demo]);

  useEffect(() => {
    if (!toast) return;
    const id = window.setTimeout(() => setToast(""), 1800);
    return () => window.clearTimeout(id);
  }, [toast]);

  /* ---------- 读目录 ---------- */
  const load = useCallback(async (dir: string) => {
    if (!dir) return;
    if (demo) {
      setItems(DEMO);
      setError("");
      return;
    }
    setLoading(true);
    try {
      const list = await invoke<FsEntry[]>("folder_read", { folder: dir });
      setItems(list);
      setError("");
      setSelected(null);
    } catch (e) {
      setItems([]);
      setError(td(String(e)));
    } finally {
      setLoading(false);
    }
  }, [demo, td]);

  /* ---------- 首次加载配置 ---------- */
  useEffect(() => {
    if (demo) {
      setFolder("桌面");
      return;
    }
    void (async () => {
      try {
        const s = await invoke<DeskSettings>("desk_get");
        setFolder(s.folder);
        if (s.folder) void load(s.folder);
      } catch {
        setError(t("载入失败"));
      }
    })();
  }, [demo, load, t]);

  /* ---------- 图标：每种类型只问一次 ---------- */
  useEffect(() => {
    if (demo) return;
    const need = new Map<string, FsEntry>();
    for (const it of items) {
      const k = iconKey(it);
      if (k in icons || tried.current.has(k)) continue;
      need.set(k, it);
    }
    if (need.size === 0) return;
    need.forEach((_, k) => tried.current.add(k));

    let cancelled = false;
    void (async () => {
      const got: Record<string, string> = {};
      for (const [k, it] of need) {
        try {
          const url = await invoke<string | null>("icon_for", {
            path: it.path,
            isDir: it.isDir,
            ext: it.ext,
          });
          if (url) got[k] = url;
        } catch {
          /* 取不到就走首字母回退 */
        }
      }
      if (!cancelled && Object.keys(got).length) setIcons((prev) => ({ ...prev, ...got }));
    })();
    return () => {
      cancelled = true;
    };
  }, [items, icons, demo]);

  /* ---------- 位置尺寸：变化后落盘 ---------- */
  useEffect(() => {
    if (demo) return;
    const w = getCurrentWindow();
    let last = "";
    const tick = async () => {
      try {
        const [pos, size, scale] = await Promise.all([
          w.outerPosition(),
          w.innerSize(),
          w.scaleFactor(),
        ]);
        const sig = `${pos.x}|${pos.y}|${size.width}|${size.height}`;
        if (sig === last) return;
        last = sig;
        await invoke("desk_save", {
          s: {
            folder: folderRef.current,
            x: pos.x / scale,
            y: pos.y / scale,
            w: size.width / scale,
            h: size.height / scale,
          },
        });
      } catch {
        /* 落盘失败不打断使用 */
      }
    };
    const id = window.setInterval(() => void tick(), 2500);
    return () => window.clearInterval(id);
  }, [demo]);

  /* ---------- 操作 ---------- */
  const openEntry = useCallback(
    async (it: FsEntry) => {
      if (demo) return;
      try {
        await invoke("shell_open", { path: it.path });
      } catch (e) {
        setToast(td(String(e)) || t("打不开这个文件"));
      }
    },
    [demo, t, td]
  );

  const pickFolder = useCallback(async () => {
    if (demo) return;
    try {
      const picked = await openDialog({ directory: true, multiple: false, title: t("选择文件夹") });
      if (typeof picked !== "string") return;
      setFolder(picked);
      tried.current.clear();
      setIcons({});
      await load(picked);
      const w = getCurrentWindow();
      const [pos, size, scale] = await Promise.all([w.outerPosition(), w.innerSize(), w.scaleFactor()]);
      await invoke("desk_save", {
        s: { folder: picked, x: pos.x / scale, y: pos.y / scale, w: size.width / scale, h: size.height / scale },
      });
    } catch (e) {
      setError(td(String(e)));
    }
  }, [demo, load, t, td]);

  const counts = useMemo(() => {
    const dirs = items.filter((i) => i.isDir).length;
    return { dirs, files: items.length - dirs };
  }, [items]);

  const title = folder ? baseName(folder) || folder : "Desk";

  return (
    <div className="cell">
      <header className="bar" data-tauri-drag-region
        onMouseDown={(e) => {
          if (e.button !== 0) return;
          const el = e.target as HTMLElement;
          if (el.closest("button, input, a, select, .pref-group")) return;
          void import("@tauri-apps/api/core")
            .then(({ invoke }) => invoke("win_start_drag"))
            .catch(() => {});
        }}
        >
        <span className="mark" />
        <span className="title" title={folder || title}>
          {title}
        </span>
        <span className="count mono">{items.length}</span>
        <div className="bar-actions" onMouseDown={(e) => e.stopPropagation()}>
          <PreferenceControls />
          <button className="icon-btn" title={t("刷新")} aria-label={t("刷新")} onClick={() => void load(folder)}>
            <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
              <path d="M21 12a9 9 0 1 1-2.6-6.4M21 3v6h-6" />
            </svg>
          </button>
          <button className="icon-btn" title={t("重新选择")} aria-label={t("重新选择")} onClick={() => void pickFolder()}>
            <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
              <path d="M3 7h6l2 2h10v10H3z" />
            </svg>
          </button>
        </div>
      </header>

      <div className="grid" onMouseDown={(e) => e.target === e.currentTarget && setSelected(null)}>
        {error && (
          <div className="state bad">
            {error}
            <button onClick={() => void pickFolder()}>{t("重新选择")}</button>
          </div>
        )}

        {!error && items.length === 0 && !loading && (
          <div className="state">
            {t("这个格子是空的")}
            {!demo && !folder && <button onClick={() => void pickFolder()}>{t("选择文件夹")}</button>}
          </div>
        )}

        {!error &&
          items.map((it) => {
            const k = iconKey(it);
            const icon = icons[k];
            return (
              <button
                key={it.path}
                className={`item${selected === it.path ? " sel" : ""}`}
                onClick={() => setSelected(it.path)}
                onDoubleClick={() => void openEntry(it)}
                title={it.name}
              >
                <span className="thumb">
                  {icon ? (
                    <img src={icon} alt="" draggable={false} />
                  ) : (
                    <span className={`fallback${it.isDir ? " dir" : ""}`}>{glyphOf(it)}</span>
                  )}
                </span>
                <span className="name">{ellipsisName(it.name, 24)}</span>
              </button>
            );
          })}
      </div>

      <span className="resize-grip" data-tauri-drag-region="false" />

      {toast && <div className="toast">{toast}</div>}
      {demo && <div className="demo-note">{t("预览模式：需要桌面外壳才能读文件夹")}</div>}
      <span className="sr-only">
        {counts.dirs} {t("个文件夹")} · {counts.files} {t("个文件")}
      </span>
    </div>
  );
}
