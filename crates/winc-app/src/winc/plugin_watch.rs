//! 在后台读取插件清单，仅在插件模块开启且有插件时继续监视目录。

use std::collections::BTreeMap;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};

use super::*;
use crate::app::plugins::{CatalogScope, OfficialOutcome, PluginCatalog, ReadDirs};

const QUIET: Duration = Duration::from_millis(180);

pub(super) struct PluginWatch {
    stop: Arc<AtomicBool>,
    wake: SyncSender<()>,
    started: Instant,
    requested: Arc<AtomicU64>,
    pub(super) deferred_unlocks: Vec<(String, u64)>,
}

impl PluginWatch {
    fn request_refresh(&self) -> u64 {
        let seq = self.requested.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.wake.try_send(());
        seq
    }

    fn start(dir: PathBuf, scope: CatalogScope, proxy: EventLoopProxy<Envelope>) -> Self {
        let (wake, changes) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let requested = Arc::new(AtomicU64::new(0));
        let req = Arc::clone(&requested);
        let notify = wake.clone();
        let started = Instant::now();
        thread::spawn(move || {
            if stopping.load(Ordering::Acquire) {
                return;
            }
            let dir = watch_path(&dir);
            crate::app::plugins::cleanup_stale_temps(&dir);
            // 插件目录和各开发插件的目录尚不存在时，由最近的现有上级目录得知它们的出现。
            let targets: Vec<PathBuf> = std::iter::once(dir.clone())
                .chain(scope.dev.iter().map(|path| watch_path(path)))
                .collect();
            let reads = Arc::new(Mutex::new(ReadDirs::default()));
            let create_watcher = || {
                RecommendedWatcher::new(
                    {
                        let notify = notify.clone();
                        let (dir, targets, reads) =
                            (dir.clone(), targets.clone(), Arc::clone(&reads));
                        move |event: notify::Result<notify::Event>| {
                            if event.as_ref().is_ok_and(|event| {
                                let reads = reads.lock().unwrap_or_else(PoisonError::into_inner);
                                !relevant(&targets, &reads, event) || only_temp(&dir, event)
                            }) {
                                return;
                            }
                            let _ = notify.try_send(());
                        }
                    },
                    notify::Config::default().with_follow_symlinks(false),
                )
            };
            let mut watcher = None;
            let mut watched = BTreeMap::new();
            let mut load = || {
                let active = || !stopping.load(Ordering::Acquire);
                let catalog = PluginCatalog::load_scope(dir.clone(), &scope, active);
                if !active() || !scope.watches(&catalog) {
                    watcher = None;
                    watched.clear();
                    return (catalog, false);
                }
                let watcher = watcher.get_or_insert_with(create_watcher);
                let next = catalog.reads();
                let changed = (watcher.as_mut())
                    .is_ok_and(|watcher| update_watches(watcher, &targets, &next, &mut watched));
                *reads.lock().unwrap_or_else(PoisonError::into_inner) = next;
                (catalog, changed)
            };
            loop {
                if stopping.load(Ordering::Acquire) {
                    return;
                }
                let seq = req.load(Ordering::Acquire);
                // 监视的目录有增减时再读一遍：登记之前和重新登记期间的改动没有事件。
                let (mut catalog, changed) = load();
                if changed {
                    catalog = load().0;
                }
                let catalog = Arc::new(catalog);
                if stopping.load(Ordering::Acquire)
                    || proxy
                        .send_event(Envelope {
                            to: Recipient::Active,
                            event: UserEvent::PluginsLoaded(started, seq, catalog),
                        })
                        .is_err()
                {
                    return;
                }
                if req.load(Ordering::Acquire) > seq {
                    continue;
                }
                if changes.recv().is_err() {
                    return;
                }
                loop {
                    if stopping.load(Ordering::Acquire) {
                        return;
                    }
                    match changes.recv_timeout(QUIET) {
                        Ok(()) => {}
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
        });
        Self {
            stop,
            wake,
            started,
            requested,
            deferred_unlocks: Vec::new(),
        }
    }
}

impl Drop for PluginWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.wake.try_send(());
    }
}

/// 事件 `event` 是否可能改变读取的结果：涉及 `reads` 中读取的内容，或是某个目标目录及其
/// 上级目录的出现、消失和改名。
fn relevant(targets: &[PathBuf], reads: &ReadDirs, event: &notify::Event) -> bool {
    use notify::event::{EventKind, ModifyKind};

    if event.need_rescan() {
        return true;
    }
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    let structural = matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
    );
    event.paths.iter().any(|path| {
        reads.concerns(path, structural)
            || (structural && targets.iter().any(|dir| dir.starts_with(path)))
    })
}

/// 按读过的目录 `reads` 调整监视，返回监视的目录是否有增减。
///
/// 各目标目录最近的现有上级目录只登记直接变化。读过的各目录同样只登记直接变化。Windows 上
/// 目录被监视时它的上级目录不能移动和改名，更新和卸载插件都要移动插件的目录，因此改为登记
/// 各目标目录连同其下各级：那里这只占一个句柄，与目录的多少无关。
fn update_watches(
    watcher: &mut RecommendedWatcher,
    targets: &[PathBuf],
    reads: &ReadDirs,
    watched: &mut BTreeMap<PathBuf, RecursiveMode>,
) -> bool {
    let direct = |dir: &Path| (dir.to_path_buf(), RecursiveMode::NonRecursive);
    let roots = (targets.iter()).filter_map(|dir| theme_watch::watch_root(dir).ok());
    let mut next: BTreeMap<_, _> = roots.map(direct).collect();
    if cfg!(windows) {
        let present = targets.iter().filter(|dir| winc_backend::fs::is_dir(dir));
        next.extend(present.map(|dir| (dir.clone(), RecursiveMode::Recursive)));
    } else {
        next.extend(reads.dirs().map(direct));
    }
    if next == *watched {
        return false;
    }
    // 一次提交全部增减：部分系统上每次增减都要重新建立监视。Windows 上各目录互不影响，逐个增减。
    #[cfg(not(windows))]
    let mut paths = watcher.paths_mut();
    let mut now = BTreeMap::new();
    for (path, mode) in watched.iter() {
        if next.get(path) == Some(mode) {
            now.insert(path.clone(), *mode);
        } else {
            #[cfg(not(windows))]
            let _ = paths.remove(path);
            #[cfg(windows)]
            let _ = watcher.unwatch(path);
        }
    }
    for (path, mode) in &next {
        if now.contains_key(path) {
            continue;
        }
        #[cfg(not(windows))]
        let added = paths.add(path, *mode);
        #[cfg(windows)]
        let added = watcher.watch(path, *mode);
        match added {
            Ok(()) => drop(now.insert(path.clone(), *mode)),
            Err(error) => eprintln!("winc: {error}"),
        }
    }
    #[cfg(not(windows))]
    if let Err(error) = paths.commit() {
        eprintln!("winc: {error}");
    }
    let changed = now != *watched;
    *watched = now;
    changed
}

/// 事件是否只涉及插件目录 `dir` 中的临时目录：克隆的仓库和安装的中间内容不改变已安装的插件，
/// 安装最后移入插件目录时另有事件。
fn only_temp(dir: &Path, event: &notify::Event) -> bool {
    !event.need_rescan()
        && !event.paths.is_empty()
        && event.paths.iter().all(|path| {
            let mut parts = path
                .strip_prefix(dir)
                .into_iter()
                .flat_map(Path::components);
            parts.next().is_some_and(|first| {
                (first.as_os_str().to_string_lossy()).starts_with(crate::app::plugins::TEMP_PREFIX)
            })
        })
}

fn watch_path(path: &Path) -> PathBuf {
    let dir = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    theme_watch::watch_root(&dir)
        .ok()
        .and_then(|root| {
            let tail = dir.strip_prefix(root).ok()?;
            Some(winc_config::files::canonicalize(root).ok()?.join(tail))
        })
        .unwrap_or(dir)
}

impl Winc {
    pub(super) fn sync_plugin_watch(&mut self) {
        let app = self.windows.first().map(|slot| &slot.app);
        let scope = app.and_then(App::catalog_scope);
        if scope == self.plugin_scope {
            return;
        }
        if let Some(watcher) = self.plugin_watcher.take() {
            for (plugin, _) in &watcher.deferred_unlocks {
                self.shared.unlock_plugin_fs(plugin);
            }
        }
        self.plugin_scope = scope;
        self.plugin_catalog = None;
        self.shared.official.unload();
        self.refresh_plugin_watch();
    }

    /// 安装、卸载和显式刷新都可以重新启动读取。新线程的首次读取序号为零。
    pub(super) fn refresh_plugin_watch(&mut self) -> Option<u64> {
        if let Some(watcher) = &self.plugin_watcher {
            return Some(watcher.request_refresh());
        }
        let scope = self.plugin_scope.clone()?;
        let proxy = self.proxy.clone()?;
        self.plugin_watcher = Some(PluginWatch::start(
            winc_config::plugins_dir()?,
            scope,
            proxy,
        ));
        Some(0)
    }

    /// 接收后台安装官方插件 `id` 的结果。写入了插件目录时等待重新读取的清单，失败而 `notify` 为真时
    /// 在请求安装的窗口中提示。
    pub(super) fn official_plugin_checked(
        &mut self,
        to: Recipient,
        id: &'static str,
        outcome: OfficialOutcome,
        notify: bool,
    ) {
        let to = match self.recipient(to) {
            Some(_) => to,
            None => Recipient::Active,
        };
        let mut seq = None;
        match outcome {
            Ok(installed) => {
                if let Some(installed) = installed {
                    if let Some(app) = self.recipient(to) {
                        app.official_plugin_installed(*installed);
                    }
                    seq = self.refresh_plugin_watch();
                } else if let Some(app) = self.recipient(to) {
                    app.ensure_official_approval(id);
                    app.language_plugin_ready(id);
                }
                self.shared.official.finish(id, seq);
            }
            Err(reason) => {
                self.shared.official.fail(id);
                if let Some(app) = self.recipient(to).filter(|_| notify) {
                    app.official_plugin_failed(id, &reason);
                }
            }
        }
        if seq.is_none() {
            for slot in &mut self.windows {
                slot.app.official_plugins_settled();
            }
        }
    }

    pub(super) fn apply_plugins(
        &mut self,
        started: Instant,
        seq: u64,
        catalog: Arc<PluginCatalog>,
    ) {
        let Some(watcher) = self.plugin_watcher.as_mut() else {
            return;
        };
        if watcher.started != started {
            return;
        }
        let mut ready = Vec::new();
        watcher.deferred_unlocks.retain(|(plugin, required)| {
            if *required <= seq {
                ready.push(plugin.clone());
                false
            } else {
                true
            }
        });
        for plugin in ready {
            self.shared.unlock_plugin_fs(&plugin);
        }
        // 只在最后一次请求的结果送达后结束线程。读取期间可能刚好安装了首个插件，
        // 此时仍要处理新请求并按其结果解锁，不能让旧空清单中断刷新。
        if seq == watcher.requested.load(Ordering::Acquire)
            && self
                .plugin_scope
                .as_ref()
                .is_none_or(|scope| !scope.watches(&catalog))
        {
            self.plugin_watcher = None;
        }
        self.shared.official.loaded(seq);
        self.plugin_catalog = Some(Arc::clone(&catalog));
        for slot in &mut self.windows {
            slot.app.receive_plugins(Some(Arc::clone(&catalog)));
            slot.app.official_lsp_settled();
            slot.app.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watch_requires_enabled_module_and_installed_or_development_plugins() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let all = CatalogScope::everything(&[]);
        let load = || PluginCatalog::load(root.to_path_buf(), &[], || true);
        let empty = load();
        assert!(!all.watches(&empty));
        assert!(CatalogScope::everything(&[root.join("dev")]).watches(&empty));
        std::fs::create_dir(root.join("acme.foo")).unwrap();
        let installed = load();
        assert!(all.watches(&installed));
        assert!(!CatalogScope::default().watches(&installed));
        std::fs::remove_dir(root.join("acme.foo")).unwrap();
        assert!(!all.watches(&load()));
    }

    /// 只涉及临时目录的事件不触发重新读取，从临时目录移入插件目录的事件仍然触发。
    #[test]
    fn events_inside_temp_folders_alone_are_ignored() {
        use notify::event::{CreateKind, EventKind, ModifyKind, RenameMode};

        let dir = Path::new("/plugins");
        let temp = dir.join("~winc-plugin-1-0/data/plugin.json");
        let event = |kind, paths: &[&Path]| {
            let event = notify::Event::new(kind);
            (paths.iter()).fold(event, |event, path| event.add_path(path.to_path_buf()))
        };
        let create = EventKind::Create(CreateKind::File);
        assert!(only_temp(dir, &event(create, &[&temp])));
        assert!(!only_temp(
            dir,
            &event(create, &[&dir.join("acme/plugin.json")])
        ));
        let rename = EventKind::Modify(ModifyKind::Name(RenameMode::Both));
        let moved = [dir.join("~winc-plugin-1-0/data"), dir.join("acme")];
        assert!(!only_temp(dir, &event(rename, &[&moved[0], &moved[1]])));
        assert!(!only_temp(dir, &event(create, &[])));
    }

    /// 尚不存在的目标目录由上级目录的出现、消失和改名得知，上级目录中的其他变化不算。
    #[test]
    fn a_missing_target_is_noticed_through_its_parents() {
        use notify::event::{CreateKind, DataChange, EventKind, ModifyKind};

        let targets = [PathBuf::from("/home/me/winc/plugins")];
        let reads = ReadDirs::default();
        let event = |kind, path: &str| notify::Event::new(kind).add_path(path.into());
        let create = EventKind::Create(CreateKind::Folder);
        let write = EventKind::Modify(ModifyKind::Data(DataChange::Content));
        assert!(relevant(&targets, &reads, &event(create, "/home/me/winc")));
        assert!(relevant(
            &targets,
            &reads,
            &event(create, "/home/me/winc/plugins")
        ));
        assert!(!relevant(&targets, &reads, &event(write, "/home/me/winc")));
        assert!(!relevant(
            &targets,
            &reads,
            &event(create, "/home/me/winc/themes")
        ));
    }

    #[test]
    fn disabling_plugins_stops_the_watch_and_rejects_late_results() {
        let mut winc = Winc::new(None, None);
        let key = winc.add_detached(App::for_test(
            winc_editor::Editor::default(),
            winc_config::Config {
                plugins_enabled: Some(true),
                ..Default::default()
            },
        ));
        winc.sync_plugin_watch();
        let (wake, rx) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let started = Instant::now();
        winc.plugin_watcher = Some(PluginWatch {
            stop: Arc::clone(&stop),
            wake,
            started,
            requested: Arc::new(AtomicU64::new(1)),
            deferred_unlocks: vec![("acme.foo".into(), 1)],
        });
        winc.shared.lock_plugin_fs("acme.foo");
        winc.app(key).config.plugins_enabled = Some(false);
        winc.sync_plugin_watch();
        assert!(stop.load(Ordering::Acquire));
        assert!(rx.try_recv().is_ok());
        assert!(!winc.shared.is_plugin_fs_locked("acme.foo"));
        assert_eq!(winc.plugin_scope, Some(CatalogScope::default()));
        let stale = PluginCatalog::load(PathBuf::new(), &[], || true);
        winc.apply_plugins(started, 1, Arc::new(stale));
        assert!(winc.plugin_catalog.is_none());
        winc.app(key).config.lsp_enabled = Some(false);
        winc.app(key).config.debug_enabled = Some(false);
        winc.sync_plugin_watch();
        assert!(winc.plugin_scope.is_none());
        assert_eq!(winc.refresh_plugin_watch(), None);
    }

    #[test]
    fn deferred_fs_unlock_waits_for_matching_catalog_seq() {
        let mut winc = Winc::new(None, None);
        winc.plugin_scope = Some(CatalogScope::everything(&[]));
        let (wake, _rx) = mpsc::sync_channel(1);
        let started = Instant::now();
        winc.plugin_watcher = Some(PluginWatch {
            stop: Arc::new(AtomicBool::new(true)),
            wake,
            started,
            requested: Arc::new(AtomicU64::new(2)),
            deferred_unlocks: vec![("acme.foo".into(), 2)],
        });
        winc.shared.lock_plugin_fs("acme.foo");
        let catalog = Arc::new(PluginCatalog::load(PathBuf::new(), &[], || true));

        winc.apply_plugins(started, 1, Arc::clone(&catalog));
        assert!(winc.shared.is_plugin_fs_locked("acme.foo"));
        assert!(winc.plugin_watcher.is_some());

        winc.apply_plugins(started, 2, catalog);
        assert!(!winc.shared.is_plugin_fs_locked("acme.foo"));
        assert!(winc.plugin_watcher.is_none());
        assert!(winc.plugin_catalog.is_some());
    }
}
