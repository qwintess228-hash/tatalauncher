import { useEffect, useRef, useState } from "react";
import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { SkinViewer, WalkingAnimation } from "skinview3d";

type Any = any;
const call = <T = Any,>(cmd: string, args?: Any) => invoke<T>(cmd, args);
const errText = (e: Any) => (typeof e === "string" ? e : e?.message ?? JSON.stringify(e));

function SkinView({ src, slim }: { src: string; slim: boolean }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    if (!ref.current) return;
    const v = new SkinViewer({ canvas: ref.current, width: 260, height: 360 });
    v.animation = new WalkingAnimation();
    v.autoRotate = true;
    v.loadSkin(src || "https://mc-heads.net/skin/MHF_Steve", { model: slim ? "slim" : "default" }).catch(() => {});
    return () => v.dispose();
  }, [src, slim]);
  return <canvas ref={ref} />;
}

function Background({ cfg, stamp, theme }: { cfg: Any; stamp: number; theme: string }) {
  const p: string = cfg.bg_path;
  const url = p ? convertFileSrc(p) + "?t=" + stamp : theme === "light" ? "/default-bg-light.svg" : "/default-bg-dark.svg";
  const isVideo = /\.(mp4|webm)$/i.test(p || "");
  const style = { filter: `blur(${cfg.bg_blur}px)`, transform: "scale(1.08)" };
  return (
    <div className="fixed inset-0 -z-10 overflow-hidden">
      {isVideo ? <video key={url} src={url} autoPlay loop muted className="w-full h-full object-cover" style={style} />
        : <img key={url} src={url} className="w-full h-full object-cover" style={style} />}
      <div className="absolute inset-0" style={{ background: `${theme === "light" ? "rgba(255,255,255," : "rgba(8,10,16,"}${cfg.bg_dim / 100})` }} />
    </div>
  );
}

const NAV = [["home", "🏠", "Главная"], ["instances", "📦", "Инстансы"], ["content", "🧩", "Контент"], ["accounts", "👤", "Аккаунты"], ["settings", "⚙️", "Настройки"]];

export default function App() {
  const [cfg, setCfg] = useState<Any>(null);
  const [page, setPage] = useState("home");
  const [instances, setInstances] = useState<Any[]>([]);
  const [sel, setSel] = useState("");
  const [logs, setLogs] = useState<string[]>([]);
  const [prog, setProg] = useState<Any>(null);
  const [stamp, setStamp] = useState(0);
  const [update, setUpdate] = useState<Any>(null);
  const [theme, setTheme] = useState<string>(localStorage.getItem("theme") || "dark");
  useEffect(() => { document.documentElement.dataset.theme = theme; localStorage.setItem("theme", theme); }, [theme]);

  const reload = async () => {
    const c = await call("get_config"); setCfg(c);
    const l = await call<Any[]>("list_instances"); setInstances(l);
    setSel((s) => (l.find((i) => i.name === s) ? s : l[0]?.name ?? ""));
  };
  const addLog = (s: string) => setLogs((l) => [...l.slice(-499), s]);
  const saveCfg = async (c: Any) => { setCfg(c); await call("save_config_cmd", { cfg: c }); };

  useEffect(() => {
    reload();
    const u1 = listen<string>("log", (e) => addLog(e.payload));
    const u2 = listen<Any>("progress", (e) => setProg(e.payload));
    import("@tauri-apps/plugin-updater").then(async (m) => { const u = await m.check(); if (u) setUpdate(u); }).catch(() => {});
    return () => { u1.then((f) => f()); u2.then((f) => f()); };
  }, []);

  if (!cfg) return <div className="p-8">Tata Launcher…</div>;
  const ctx = { cfg, saveCfg, reload, instances, sel, setSel, logs, addLog, prog, setProg, setStamp, theme, setTheme };

  return (
    <>
      <Background cfg={cfg} stamp={stamp} theme={theme} />
      <div className="h-full flex gap-4 p-4">
        <aside className="glass w-56 p-3 flex flex-col gap-1 shrink-0">
          <div className="text-xl font-extrabold px-3 py-3 text-sakura-300">Tata Launcher</div>
          {NAV.map(([id, ic, label]) => (
            <button key={id} className={"nav " + (page === id ? "active" : "")} onClick={() => setPage(id)}><span>{ic}</span>{label}</button>
          ))}
          <div className="flex-1" />
          {update && <button className="btn text-sm" onClick={async () => { try { await update.downloadAndInstall(); } catch (e) { addLog(errText(e)); } }}>⬆ Обновить до {update.version}</button>}
        </aside>
        <main className="flex-1 min-w-0 overflow-auto">
          <div key={page} className="page h-full">
            {page === "home" && <Home {...ctx} />}
            {page === "instances" && <Instances {...ctx} />}
            {page === "content" && <Content {...ctx} />}
            {page === "accounts" && <Accounts {...ctx} />}
            {page === "settings" && <Settings {...ctx} />}
          </div>
        </main>
      </div>
    </>
  );
}

function Home({ cfg, instances, sel, setSel, logs, addLog, prog, setProg }: Any) {
  const [busy, setBusy] = useState(false);
  const [skin, setSkin] = useState({ data_url: "", slim: false });
  const acc = cfg.accounts.find((a: Any) => a.id === cfg.selected);
  useEffect(() => { if (acc) call("skin_preview").then(setSkin).catch(() => setSkin({ data_url: "", slim: false })); }, [cfg.selected]);
  const play = async () => {
    setBusy(true);
    try { await call("launch", { instance: sel }); addLog("Игра завершена"); } catch (e) { addLog("Ошибка: " + errText(e)); }
    setBusy(false); setProg(null);
  };
  const pct = prog && prog.total ? Math.round((prog.done / prog.total) * 100) : 0;
  return (
    <div className="h-full flex gap-4">
      <div className="glass p-4 flex flex-col items-center w-[300px] shrink-0">
        <SkinView src={skin.data_url} slim={skin.slim} />
        <div className="mt-2 font-bold text-lg">{acc ? acc.name : "Нет аккаунта"}</div>
        <div className="text-xs opacity-60">{acc ? acc.kind : "Добавьте аккаунт во вкладке «Аккаунты»"}</div>
      </div>
      <div className="flex-1 flex flex-col gap-4 min-w-0">
        <div className="glass p-4 flex flex-col gap-3">
          <select className="inp" value={sel} onChange={(e) => setSel(e.target.value)}>
            {instances.length === 0 && <option>Нет инстансов — создайте во вкладке «Инстансы»</option>}
            {instances.map((i: Any) => <option key={i.name} value={i.name}>{i.name} — {i.mc_version} {i.loader}</option>)}
          </select>
          <button className="btn btn-primary text-2xl py-4" disabled={busy || !sel || !acc} onClick={play}>{busy ? "Запуск…" : "▶ Играть"}</button>
          {prog && <div>
            <div className="text-sm opacity-80 mb-1">{prog.label}: {prog.done}/{prog.total}</div>
            <div className="h-3 rounded-full bg-black/40 overflow-hidden"><div className="h-full bg-gradient-to-r from-sakura-400 to-sakura-200 transition-all" style={{ width: pct + "%" }} /></div>
          </div>}
        </div>
        <div className="glass p-3 flex-1 min-h-0 overflow-auto font-mono text-xs whitespace-pre-wrap">
          {logs.length === 0 ? <span className="opacity-50">Консоль логов…</span> : logs.map((l: string, i: number) => <div key={i}>{l}</div>)}
        </div>
      </div>
    </div>
  );
}

function Instances({ instances, reload, addLog }: Any) {
  const [versions, setVersions] = useState<Any[]>([]);
  const [types, setTypes] = useState("release");
  const [name, setName] = useState("");
  const [mc, setMc] = useState("");
  const [loader, setLoader] = useState("vanilla");
  const [busy, setBusy] = useState(false);
  useEffect(() => { call<Any[]>("get_versions").then((v) => { setVersions(v); }).catch((e) => addLog(errText(e))); }, []);
  const list = versions.filter((v) => v.type === types);
  useEffect(() => { if (list.length && !list.find((v) => v.id === mc)) setMc(list[0].id); }, [types, versions]);
  const wrap = async (f: () => Promise<Any>) => { setBusy(true); try { await f(); await reload(); } catch (e) { addLog("Ошибка: " + errText(e)); } setBusy(false); };
  return (
    <div className="glass p-5 h-full overflow-auto flex flex-col gap-4">
      <h2 className="text-xl font-bold">Новый инстанс</h2>
      <div className="flex flex-wrap gap-2">
        <input className="inp" placeholder="Название" value={name} onChange={(e) => setName(e.target.value)} />
        <select className="inp" value={types} onChange={(e) => setTypes(e.target.value)}>
          {["release", "snapshot", "old_beta", "old_alpha"].map((t) => <option key={t}>{t}</option>)}
        </select>
        <select className="inp" value={mc} onChange={(e) => setMc(e.target.value)}>{list.map((v) => <option key={v.id}>{v.id}</option>)}</select>
        <select className="inp" value={loader} onChange={(e) => setLoader(e.target.value)}>
          {["vanilla", "fabric", "quilt", "forge", "neoforge"].map((t) => <option key={t}>{t}</option>)}
        </select>
        <button className="btn btn-primary" disabled={busy || !name || !mc} onClick={() => wrap(() => call("create_instance", { name, mcVersion: mc, loader }))}>Создать</button>
        <button className="btn" disabled={busy} onClick={async () => {
          const f = await open({ filters: [{ name: "Modpack", extensions: ["mrpack", "zip"] }] });
          if (typeof f === "string") wrap(() => call("import_modpack", { path: f }));
        }}>📥 Импорт .mrpack / .zip</button>
      </div>
      {busy && <div className="text-sm text-sakura-300">Идёт установка, смотрите прогресс на главной…</div>}
      <h2 className="text-xl font-bold mt-2">Инстансы</h2>
      <div className="grid grid-cols-2 xl:grid-cols-3 gap-3">
        {instances.map((i: Any) => (
          <div key={i.name} className="glass p-4 flex flex-col gap-1">
            <div className="font-bold">{i.name}</div>
            <div className="text-sm opacity-70">{i.mc_version} · {i.loader}</div>
            <button className="btn text-sm mt-2" onClick={() => wrap(() => call("delete_instance", { name: i.name }))}>🗑 Удалить</button>
          </div>
        ))}
      </div>
    </div>
  );
}

function Content({ instances, sel, addLog }: Any) {
  const [q, setQ] = useState("");
  const [kind, setKind] = useState("mod");
  const [source, setSource] = useState("all");
  const [hits, setHits] = useState<Any[]>([]);
  const [busy, setBusy] = useState(false);
  const inst = instances.find((i: Any) => i.name === sel);
  const search = async () => {
    if (!inst) return;
    setBusy(true);
    try { setHits(await call("search_content", { query: q, kind, source, mcVersion: inst.mc_version, loader: inst.loader })); } catch (e) { addLog(errText(e)); }
    setBusy(false);
  };
  useEffect(() => { search(); }, [kind, source, sel]);
  return (
    <div className="glass p-5 h-full overflow-auto flex flex-col gap-3">
      <div className="text-sm opacity-70">Инстанс: {inst ? `${inst.name} (${inst.mc_version} ${inst.loader})` : "не выбран (выберите на главной)"}</div>
      <div className="flex flex-wrap gap-2 items-center">
        <input className="inp flex-1 min-w-[200px]" placeholder="Поиск…" value={q} onChange={(e) => setQ(e.target.value)} onKeyDown={(e) => e.key === "Enter" && search()} />
        <select className="inp" value={kind} onChange={(e) => setKind(e.target.value)}>
          <option value="mod">Моды</option><option value="resourcepack">Ресурспаки</option><option value="shader">Шейдеры</option>
        </select>
        {[["modrinth", "Только Modrinth"], ["curseforge", "Только CurseForge"], ["all", "Все вместе"]].map(([v, l]) => (
          <label key={v} className="flex items-center gap-1 text-sm"><input type="radio" checked={source === v} onChange={() => setSource(v)} />{l}</label>
        ))}
        <button className="btn" onClick={search}>🔍</button>
      </div>
      {busy && <div className="opacity-60">Загрузка…</div>}
      <div className="flex flex-col gap-2">
        {hits.map((h) => (
          <div key={h.source + h.id} className="glass p-3 flex gap-3 items-center">
            <img src={h.icon || ""} className="w-14 h-14 rounded-xl object-cover bg-black/30" />
            <div className="flex-1 min-w-0">
              <div className="font-bold">{h.title} <span className="text-xs opacity-60">· {h.source}</span></div>
              <div className="text-sm opacity-75 line-clamp-2">{h.description}</div>
              <div className="text-xs opacity-60">⬇ {Number(h.downloads).toLocaleString()}</div>
            </div>
            <button className="btn btn-primary" disabled={!inst} onClick={async () => {
              try { await call("install_content", { instance: inst.name, source: h.source, id: h.id, kind }); addLog(`Установлено: ${h.title}`); } catch (e) { addLog("Ошибка: " + errText(e)); }
            }}>Установить</button>
          </div>
        ))}
      </div>
    </div>
  );
}

function Accounts({ cfg, reload, addLog }: Any) {
  const [nick, setNick] = useState("");
  const [eu, setEu] = useState(""); const [ep, setEp] = useState("");
  const [dev, setDev] = useState<Any>(null);
  const [skins, setSkins] = useState<Any[]>([]);
  const [sname, setSname] = useState(""); const [smodel, setSmodel] = useState("classic");
  const loadSkins = () => call("list_skins").then(setSkins);
  useEffect(() => { loadSkins(); }, []);
  const run = async (f: () => Promise<Any>) => { try { await f(); await reload(); } catch (e) { addLog("Ошибка: " + errText(e)); alert(errText(e)); } };
  return (
    <div className="h-full overflow-auto flex flex-col gap-4">
      <div className="glass p-5 flex flex-col gap-3">
        <h2 className="text-xl font-bold">Аккаунты</h2>
        {cfg.accounts.map((a: Any) => (
          <div key={a.id} className={"glass p-3 flex items-center gap-3 " + (cfg.selected === a.id ? "ring-2 ring-sakura-400" : "")}>
            <div className="flex-1"><b>{a.name}</b> <span className="text-xs opacity-60">{a.kind}</span></div>
            <button className="btn" onClick={() => run(() => call("select_account", { id: a.id }))}>Выбрать</button>
            <button className="btn" onClick={() => run(() => call("remove_account", { id: a.id }))}>🗑</button>
          </div>
        ))}
        <div className="flex flex-wrap gap-2">
          <input className="inp" placeholder="Оффлайн-ник" value={nick} onChange={(e) => setNick(e.target.value)} />
          <button className="btn" disabled={!nick} onClick={() => run(() => call("add_offline", { name: nick }))}>+ Оффлайн</button>
        </div>
        <div className="flex flex-wrap gap-2">
          <input className="inp" placeholder="Ely.by логин/email" value={eu} onChange={(e) => setEu(e.target.value)} />
          <input className="inp" type="password" placeholder="Пароль (или пароль:код 2FA)" value={ep} onChange={(e) => setEp(e.target.value)} />
          <button className="btn" onClick={() => run(() => call("elyby_login", { username: eu, password: ep }))}>+ Ely.by</button>
        </div>
        <div className="flex flex-wrap gap-2 items-center">
          <button className="btn" onClick={() => run(async () => {
            const d = await call<Any>("ms_device_start"); setDev(d);
            try { await call("ms_device_finish", { deviceCode: d.device_code, interval: d.interval }); } finally { setDev(null); }
          })}>+ Microsoft</button>
          {dev && <span>Откройте <b>{dev.verification_uri}</b> и введите код <b className="text-sakura-300 text-lg">{dev.user_code}</b></span>}
        </div>
      </div>
      <div className="glass p-5 flex flex-col gap-3">
        <h2 className="text-xl font-bold">Гардероб скинов</h2>
        <div className="flex flex-wrap gap-2">
          <input className="inp" placeholder="Название скина" value={sname} onChange={(e) => setSname(e.target.value)} />
          <select className="inp" value={smodel} onChange={(e) => setSmodel(e.target.value)}><option value="classic">Classic</option><option value="slim">Slim</option></select>
          <button className="btn btn-primary" onClick={async () => {
            const f = await open({ filters: [{ name: "PNG", extensions: ["png"] }] });
            if (typeof f === "string") run(async () => { try { await call("upload_skin", { path: f, name: sname || "Скин", model: smodel }); } finally { await loadSkins(); } });
          }}>Загрузить PNG</button>
        </div>
        <div className="grid grid-cols-4 xl:grid-cols-6 gap-3">
          {skins.map((s) => (
            <div key={s.id} className="glass p-2 flex flex-col items-center gap-1">
              <div className="w-24 h-24 rounded-lg bg-black/30" style={{ backgroundImage: `url(${s.data_url})`, backgroundSize: "768px 768px", backgroundPosition: "-96px -96px", imageRendering: "pixelated" }} />
              <div className="text-sm truncate max-w-full">{s.name}</div>
              <div className="flex gap-1">
                <button className="btn text-xs !px-2" onClick={() => run(() => call("apply_skin", { id: s.id }))}>Применить</button>
                <button className="btn text-xs !px-2" onClick={() => run(async () => { await call("delete_skin", { id: s.id }); await loadSkins(); })}>🗑</button>
              </div>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

function Settings({ cfg, saveCfg, addLog, setStamp, theme, setTheme }: Any) {
  const [maxRam, setMaxRam] = useState(8192);
  useEffect(() => { call<number>("system_ram").then(setMaxRam); }, []);
  const set = (k: string, v: Any) => saveCfg({ ...cfg, [k]: v });
  return (
    <div className="glass p-5 h-full overflow-auto flex flex-col gap-4">
      <h2 className="text-xl font-bold">Настройки</h2>
      <label>Оперативная память: <b>{(cfg.ram_mb / 1024).toFixed(1)} ГБ</b> ({cfg.ram_mb} МБ, максимум {maxRam} МБ)
        <input type="range" className="w-full" min={1024} max={maxRam} step={256} value={cfg.ram_mb} onChange={(e) => set("ram_mb", +e.target.value)} />
      </label>
      <div className="flex gap-2 items-center flex-wrap">Окно игры:
        <input className="inp w-24" type="number" value={cfg.width} onChange={(e) => set("width", +e.target.value)} />×
        <input className="inp w-24" type="number" value={cfg.height} onChange={(e) => set("height", +e.target.value)} />
        <label className="flex gap-1 items-center"><input type="checkbox" checked={cfg.fullscreen} onChange={(e) => set("fullscreen", e.target.checked)} />Полный экран</label>
      </div>
      <label className="flex flex-col gap-1">Аргументы JVM
        <input className="inp" value={cfg.jvm_args} onChange={(e) => set("jvm_args", e.target.value)} />
      </label>
      <div className="flex gap-2 items-center">
        <span className="opacity-80 truncate">Папка данных: {cfg.data_root}</span>
        <button className="btn" onClick={async () => { const d = await open({ directory: true }); if (typeof d === "string") set("data_root", d); }}>Изменить</button>
      </div>
      <div className="flex gap-2 items-center">Тема:
        <button className={"btn " + (theme === "dark" ? "btn-primary" : "")} onClick={() => setTheme("dark")}>🌙 Тёмная</button>
        <button className={"btn " + (theme === "light" ? "btn-primary" : "")} onClick={() => setTheme("light")}>☀️ Светлая</button>
      </div>
      <h3 className="font-bold mt-2">Фон</h3>
      <div className="flex gap-2 flex-wrap">
        <button className="btn" onClick={async () => {
          const f = await open({ filters: [{ name: "Media", extensions: ["png", "jpg", "jpeg", "webp", "gif", "mp4", "webm"] }] });
          if (typeof f === "string") { try { await call("set_background", { path: f }); const c = await call("get_config"); await saveCfg(c); setStamp(Date.now()); } catch (e) { addLog(errText(e)); } }
        }}>Загрузить свой фон</button>
        <button className="btn" onClick={() => set("bg_path", "")}>Стандартный фон</button>
      </div>
      <label>Размытие фона: {cfg.bg_blur}px<input type="range" className="w-full" min={0} max={40} value={cfg.bg_blur} onChange={(e) => set("bg_blur", +e.target.value)} /></label>
      <label>Затемнение: {cfg.bg_dim}%<input type="range" className="w-full" min={0} max={90} value={cfg.bg_dim} onChange={(e) => set("bg_dim", +e.target.value)} /></label>
    </div>
  );
}
