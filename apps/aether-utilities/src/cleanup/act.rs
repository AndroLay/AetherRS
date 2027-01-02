//! What a click or a key leads to.

use super::*;

/// What must wait until the state is no longer in use: everything that opens a window or asks something.
#[derive(Default)]
struct Todo {
    open_path: Option<PathBuf>,
    reveal: Option<PathBuf>,
    pick: bool,
    pick_dev: bool,
    /// The name of a program, and the command that removes it.
    uninstall_req: Option<(String, String)>,
    /// A name for the file, and the table that goes in.
    save: Option<(String, String)>,
    /// What the window is started with when it goes on as administrator.
    rights: Option<String>,
    ask: Option<String>,
}

/// The left button went down at this place of the window.
pub(super) fn click(h: HWND, px: f32, py: f32) {
    let cap_consumed = STATE.with(|c| {
        c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).is_some_and(|st| {
            chrome::handle_client_caption_click(h, px / st.scale, py / st.scale, st.w)
        })
    });
    if cap_consumed {
        return;
    }
    let todo = with(|st| {
        let todo = st.choose(st.hit_at(px / st.scale, py / st.scale));
        st.redraw();
        todo
    });
    if let Some(todo) = todo {
        finish(h, todo);
    }
}

/// Double-click zooms into a folder box on the Disk map.
pub(super) fn dblclick(h: HWND, px: f32, py: f32) {
    let todo = with(|st| {
        let hit = st.hit_at(px / st.scale, py / st.scale);
        let todo = if let Hit::MapBox(i) = hit {
            st.map_click(Hit::MapBox(i));
            Todo::default()
        } else {
            Todo::default()
        };
        st.redraw();
        todo
    });
    if let Some(todo) = todo {
        finish(h, todo);
    }
}

/// Right-click context menu on a Disk map treemap box (Zoom in / Open in Explorer / Copy path).
pub(super) fn right_click(h: HWND, px: f32, py: f32) {
    let target = with(|st| {
        if st.tab != Tab::Map || st.disk.view != disk::View::Boxes {
            return None;
        }
        let Hit::MapBox(i) = st.hit_at(px / st.scale, py / st.scale) else { return None };
        let root = st.map.as_ref()?;
        let cur = map::at(root, &st.map_way)?;
        let kid = cur.kids.get(i)?;
        let mut way = st.map_way.clone();
        way.push(i);
        let p = map::path(root, &way);
        Some((i, kid.folder && !kid.kids.is_empty(), p))
    })
    .flatten();
    let Some((idx, can_zoom, path)) = target else { return };
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        if can_zoom {
            let m_zoom = to_wide_z("Zoom in");
            let _ = crate::lang::AppendMenuW(menu, MF_STRING, 1, pcw(&m_zoom));
        }
        let m_open = to_wide_z("Open in Explorer");
        let m_copy = to_wide_z("Copy path");
        let _ = crate::lang::AppendMenuW(menu, MF_STRING, 2, pcw(&m_open));
        let _ = crate::lang::AppendMenuW(menu, MF_STRING, 3, pcw(&m_copy));
        let mut pt = windows::Win32::Foundation::POINT::default();
        let _ = GetCursorPos(&mut pt);
        let cmd = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), h, None);
        let _ = DestroyMenu(menu);
        match cmd.0 {
            1 => {
                with(|st| {
                    st.map_click(Hit::MapBox(idx));
                    st.redraw();
                });
            }
            2 => {
                let _ = aether_shell_core::files::file_ops::reveal_path(&path);
            }
            3 => {
                aether_core::clipboard::set_text(h, &path.to_string_lossy());
            }
            _ => {}
        }
    }
}

impl AppState {
    fn choose(&mut self, hit: Hit) -> Todo {
        let mut todo = Todo::default();
        match hit {
            Hit::DriveAll => {
                self.dev_all_drives = true;
                self.dev_root = None;
                self.scroll = 0.0;
            }
            Hit::Drive(i) => {
                if self.tab == Tab::Developer {
                    self.dev_all_drives = false;
                    self.dev_root = None;
                    self.scroll = 0.0;
                }
                if (i != self.drive_idx || self.disk.folder.is_some()) && i < self.drives.len() {
                    self.drive_idx = i;
                    self.disk.folder = None;
                    self.start_scan();
                    if self.tab == Tab::Map {
                        self.start_map(true);
                    }
                }
            }
            Hit::Tab(t) => {
                self.tab = t;
                self.scroll = 0.0;
                self.status.clear();
                match t {
                    Tab::Map => self.start_map(false),
                    Tab::Developer => self.start_dev_scan(false),
                    Tab::Apps => self.start_apps_scan(false),
                    _ => {}
                }
            }
            Hit::Row(i) => {
                if let Some(cat) = self.cats.get_mut(i) {
                    cat.checked = !cat.checked;
                    self.status.clear();
                }
            }
            Hit::DevRow(i) => {
                if let Some(t) = self.dev_targets.get_mut(i) {
                    t.checked = !t.checked;
                    self.status.clear();
                }
            }
            Hit::DevOpen(i) => {
                todo.open_path = self.dev_targets.get(i).map(|t| t.path.clone());
            }
            Hit::DevPickRoot => todo.pick_dev = true,
            Hit::DevSelectStale => {
                let vis = self.dev_visible_indices();
                for t in &mut self.dev_targets {
                    t.checked = false;
                }
                for i in vis {
                    let t = &mut self.dev_targets[i];
                    t.checked = !t.active_project && t.age_days >= 14;
                }
                self.status.clear();
            }
            Hit::DevSelectNone => {
                for t in &mut self.dev_targets {
                    t.checked = false;
                }
                self.status.clear();
            }
            Hit::AppOpen(i) => {
                todo.open_path = self.apps.get(i).and_then(|a| a.location.clone());
            }
            Hit::AppUninstall(i) => {
                if let Some(app) = self.apps.get(i) {
                    todo.uninstall_req = Some((app.name.clone(), app.uninstall_cmd.clone()));
                }
            }
            Hit::AppSortToggle => {
                self.app_sort = match self.app_sort {
                    AppSort::ActualDesc => AppSort::NameAsc,
                    AppSort::NameAsc => AppSort::ActualDesc,
                };
                self.scroll = 0.0;
            }
            Hit::AppFilterClear => {
                self.app_filter.clear();
                self.scroll = 0.0;
            }
            Hit::OpenBucket(i) => {
                todo.open_path = self.buckets.get(i).and_then(|b| b.path.clone());
            }
            Hit::SelectAll => {
                for cat in &mut self.cats {
                    cat.checked = true;
                }
                self.status.clear();
            }
            Hit::SelectNone => {
                for cat in &mut self.cats {
                    cat.checked = false;
                }
                self.status.clear();
            }
            Hit::Rescan if self.tab == Tab::Map => self.start_map(true),
            Hit::Rescan if self.tab == Tab::Developer => self.start_dev_scan(true),
            Hit::Rescan if self.tab == Tab::Apps => self.start_apps_scan(true),
            h @ (Hit::MapBox(_) | Hit::MapUp | Hit::MapShow) => self.map_click(h),
            Hit::DiskPick => todo.pick = true,
            Hit::DiskSave => todo.save = self.disk_table(),
            Hit::TwinsGo => todo.ask = self.twins_question(),
            h @ (Hit::DiskView(_) | Hit::DiskRow(_) | Hit::DiskClear | Hit::TwinMark(_) | Hit::TwinsExtra | Hit::TwinsNone) => todo.reveal = self.disk_click(h),
            Hit::Rescan => self.start_scan(),
            // Some places belong to Windows: this window goes on as administrator.
            Hit::CleanBtn if self.tab == Tab::Cleanup && self.sandbox.is_none() && self.cats.iter().any(|c| c.checked && c.needs_admin && c.files > 0) && !crate::taskmgr::actions::is_admin() => {
                let ids: Vec<&str> = self.cats.iter().filter(|c| c.checked).map(|c| c.id).collect();
                let drive = self.drives.get(self.drive_idx).map_or("C", |d| &d.root[..1]);
                todo.rights = Some(format!("--drive={drive} --select={}", ids.join(",")));
            }
            Hit::CleanBtn => {
                self.confirm_dev = self.tab == Tab::Developer;
                self.confirm_open = true;
                self.hover = Hit::None;
            }
            Hit::ConfirmCancel => {
                self.confirm_open = false;
                self.confirm_dev = false;
                self.hover = Hit::None;
            }
            Hit::ConfirmDelete => {
                if self.confirm_dev {
                    self.start_dev_clean();
                } else {
                    self.start_clean();
                }
            }
            Hit::None => {}
        }
        todo
    }

    /// F5: look again at what this tab shows.
    pub(super) fn again(&mut self) {
        if !self.confirm_open {
            match self.tab {
                Tab::Developer => self.start_dev_scan(true),
                Tab::Apps => self.start_apps_scan(true),
                Tab::Map => self.start_map(true),
                _ => self.start_scan(),
            }
            self.redraw();
        }
    }
}

fn finish(h: HWND, todo: Todo) {
    // SAFETY: dialogs and starting programs from the thread of our own window; every text lives through its call.
    unsafe {
        if let (Some(args), Ok(exe)) = (todo.rights, std::env::current_exe()) {
            let (f, a) = (to_wide_z(&exe.to_string_lossy()), to_wide_z(&args));
            // Windows asks for permission itself. The new window takes the place of this one.
            if ShellExecuteW(Some(h), windows::core::w!("runas"), pcw(&f), pcw(&a), PCWSTR::null(), SW_SHOWNORMAL).0 as usize > 32 {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            } else {
                with(|st| {
                    st.cats.iter_mut().filter(|c| c.needs_admin).for_each(|c| c.checked = false);
                    st.status = "Permission was not given. What needs it is left out now.".into();
                });
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
        if let Some(p) = todo.reveal {
            let _ = aether_shell_core::files::file_ops::reveal_path(&p);
        }
        if let Some(q) = todo.ask {
            let (a, b) = (to_wide_z(&crate::lang::tr(&q)), to_wide_z(&crate::lang::tr("Disk Cleanup")));
            if crate::lang::MessageBoxW(Some(h), pcw(&a), pcw(&b), MB_OKCANCEL | MB_ICONQUESTION) == IDOK {
                with(|st| {
                    st.recycle_twins();
                    let _ = InvalidateRect(Some(h), None, false);
                });
            }
        }
        if let Some((name, table)) = todo.save {
            if let Some(p) = crate::dialogs::save_file_dialog(h, &name) {
                if aether_core::save::write(std::path::Path::new(&p), table.as_bytes()).is_err() {
                    let (a, b) = (to_wide_z(&crate::lang::tr("The file could not be written")), to_wide_z(&crate::lang::tr("Disk Cleanup")));
                    let _ = crate::lang::MessageBoxW(Some(h), pcw(&a), pcw(&b), MB_OK);
                }
            }
        }
        if todo.pick_dev {
            if let Some(p) = crate::dialogs::pick_folder(&crate::lang::tr("Choose a developer folder"), "") {
                with(|st| {
                    st.dev_root = Some(p.into());
                    st.start_dev_scan(true);
                    let _ = InvalidateRect(Some(h), None, false);
                });
            }
        }
        if let Some((app_name, cmd)) = todo.uninstall_req {
            let q = crate::lang::tr("Run the uninstaller for {}?").replace("{}", &app_name);
            let (a, b) = (to_wide_z(&q), to_wide_z(&crate::lang::tr("Applications")));
            if crate::lang::MessageBoxW(Some(h), pcw(&a), pcw(&b), MB_OKCANCEL | MB_ICONQUESTION) == IDOK {
                launch_uninstall(h, &cmd);
            }
        }
        if todo.pick {
            if let Some(p) = crate::dialogs::pick_folder(&crate::lang::tr("Choose a folder"), "") {
                with(|st| {
                    st.disk.folder = Some(p.into());
                    st.start_map(true);
                    let _ = InvalidateRect(Some(h), None, false);
                });
            }
        }
        if let Some(p) = todo.open_path {
            let files_exe = aether_core::ini::install_dir().join("aetherfiles.exe");
            if files_exe.is_file() {
                aether_core::proc::run(Some(h), &files_exe, &[&p]);
            } else {
                let pw = to_wide_z(&p.to_string_lossy());
                let _ = ShellExecuteW(None, PCWSTR::null(), pcw(&pw), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
            }
        }
    }
}

fn launch_uninstall(hwnd: HWND, cmd: &str) {
    let (exe, args) = aether_core::proc::split_command(cmd);
    if exe.is_empty() {
        return;
    }
    let Err(code) = aether_core::proc::open(hwnd, &exe, &args, "") else { return };
    if code == aether_core::proc::CANCELLED {
        return;
    }
    crate::log::log(&format!("cleanup: the uninstaller did not start, error {code}"));
    let text = match code {
        2 | 3 => crate::lang::tr("The uninstaller of this app is missing. Remove the app in Windows Settings, under Installed apps.").into_owned(),
        _ => crate::lang::tr("The uninstaller could not be started (error {})").replace("{}", &code.to_string()),
    };
    let (a, b) = (to_wide_z(&text), to_wide_z(&crate::lang::tr("Applications")));
    // SAFETY: both texts end with a zero and live until the message is closed.
    unsafe { crate::lang::MessageBoxW(Some(hwnd), pcw(&a), pcw(&b), MB_OK | MB_ICONWARNING) };
}
