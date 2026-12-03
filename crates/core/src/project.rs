use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub id: String,
    pub root: PathBuf,
}

const MARKERS: &[&str] = &[
    "Cargo.toml", "package.json", "pyproject.toml", "go.mod", "deno.json", "build.gradle", "build.gradle.kts",
    "pom.xml", "Gemfile", "composer.json", "project.godot", "CMakeLists.txt", "Makefile", ".magicbox",
];
const CODE_DIRS: &[&str] = &["Projects", "projects", "code", "src", "dev", "repos", "magicbox", "active"];
const MAX_EDITOR_FOLDERS: usize = 512;

pub fn project_of(path: &Path) -> Option<Project> {
    let open = |start: &Path| EDITOR.lock().ok().and_then(|e| opened_in_editor(start, &e.list));
    project_in(path, dirs::home_dir().as_deref(), open)
}

// Git first, then a project marker file, then the deeper of a folder an editor has open and a folder right inside a code
// folder.
fn project_in(path: &Path, home: Option<&Path>, open: impl Fn(&Path) -> Option<Project>) -> Option<Project> {
    let start = if path.is_file() { path.parent()? } else { path };
    // A home folder kept in git (dotfiles) is no project, and the folders in it are as if it weren't.
    let Some(root) = start.ancestors().find(|a| a.join(".git").exists()).filter(|&r| home != Some(r)) else {
        let plain = home.and_then(|h| folder_project(start, h));
        if let Some((p, true)) = plain {
            return Some(p);
        }
        return open(start).into_iter().chain(plain.map(|(p, _)| p)).max_by_key(|p| p.root.components().count());
    };
    let id = git_config(root)
        .and_then(|c| fs::read_to_string(c).ok())
        .and_then(|c| origin_url(&c))
        .and_then(|u| normalize_remote(&u))
        .or_else(|| root.file_name().map(|n| n.to_string_lossy().into_owned()))?;
    Some(Project { id, root: root.to_path_buf() })
}

/// Tools that install as a git clone (nvm in ~/.nvm, Homebrew in /opt/homebrew, pyenv, asdf) are projects to git, and
/// every program they install sits inside one. A project the person works on is under home with no hidden folder on the way.
pub fn own_folder(root: &Path) -> bool {
    dirs::home_dir().is_some_and(|home| in_home(root, &home) || home.canonicalize().is_ok_and(|real| in_home(root, &real)))
}

fn in_home(root: &Path, home: &Path) -> bool {
    root.strip_prefix(home).is_ok_and(|rel| !rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')))
}

/// Where a tool keeps its own files: a hidden folder in home (plugins, version managers), the temp folders a runner like bunx
/// downloads into, the OS's install folders. A program that runs from there sits in a git checkout it never asked to be a project.
/// Real projects also live outside home (D:\code, /Volumes/USB, /mnt/data), so being outside home is not enough to call it a tool folder.
pub fn tool_folder(root: &Path) -> bool {
    let mut homes = Vec::new();
    let temp = std::env::temp_dir();
    let mut roots: Vec<PathBuf> = temp.canonicalize().into_iter().collect();
    roots.push(temp);
    if let Some(home) = dirs::home_dir() {
        homes.extend(home.canonicalize());
        homes.push(home);
    }
    #[cfg(windows)]
    {
        roots.extend(homes.iter().map(|h| h.join("AppData")));
        roots.extend(["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(|v| std::env::var_os(v)).map(PathBuf::from));
    }
    #[cfg(unix)]
    roots.extend(
        ["/tmp", "/var/tmp", "/private/tmp", "/private/var/folders", "/opt", "/usr", "/Library", "/System", "/nix", "/snap"].map(PathBuf::from),
    );
    tool_folder_in(root, &homes, &roots)
}

fn tool_folder_in(root: &Path, homes: &[PathBuf], roots: &[PathBuf]) -> bool {
    homes.iter().any(|h| root.starts_with(h) && !in_home(root, h)) || roots.iter().any(|b| under(root, b))
}

fn under(root: &Path, base: &Path) -> bool {
    if cfg!(windows) {
        Path::new(&root.to_string_lossy().to_lowercase()).starts_with(base.to_string_lossy().to_lowercase())
    } else {
        root.starts_with(base)
    }
}

pub fn git_config(root: &Path) -> Option<PathBuf> {
    let dot = root.join(".git");
    if dot.is_dir() {
        return Some(dot.join("config"));
    }
    let text = fs::read_to_string(&dot).ok()?;
    let gitdir = root.join(text.trim().strip_prefix("gitdir:")?.trim());
    match fs::read_to_string(gitdir.join("commondir")) {
        Ok(c) => Some(gitdir.join(c.trim()).join("config")),
        Err(_) => Some(gitdir.join("config")),
    }
}

// No git: the topmost folder under home with a project marker file (true), else the direct child of a code folder like
// ~/Projects (false).
fn folder_project(start: &Path, home: &Path) -> Option<(Project, bool)> {
    let rel = start.strip_prefix(home).ok()?;
    if rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
        return None;
    }
    let mut cur = home.to_path_buf();
    let mut fallback = None;
    let mut parent_is_code_dir = false;
    for comp in rel.components() {
        cur.push(comp);
        let name = comp.as_os_str().to_string_lossy();
        if MARKERS.iter().any(|m| cur.join(m).exists()) {
            return Some((Project { id: name.into_owned(), root: cur }, true));
        }
        if parent_is_code_dir && fallback.is_none() {
            fallback = Some(Project { id: name.to_string(), root: cur.clone() });
        }
        parent_is_code_dir = CODE_DIRS.contains(&name.as_ref());
    }
    fallback.map(|p| (p, false))
}

// The deepest folder an editor has open that holds `start`: WakaTime names a project with no git after it.
fn opened_in_editor(start: &Path, open: &[PathBuf]) -> Option<Project> {
    let root = open.iter().filter(|f| under(start, f)).max_by_key(|f| f.components().count())?;
    Some(Project { id: root.file_name()?.to_string_lossy().into_owned(), root: root.clone() })
}

/// The folders people have open in their editors, as the WakaTime plugins report them, kept on disk so the projects
/// they name outlast a restart.
struct EditorFolders {
    path: Option<PathBuf>,
    list: Vec<PathBuf>,
    changed: bool,
}

static EDITOR: Mutex<EditorFolders> = Mutex::new(EditorFolders { path: None, list: Vec::new(), changed: false });

pub fn load_editor_folders(path: PathBuf) {
    let list: Vec<PathBuf> = fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    if let Ok(mut e) = EDITOR.lock() {
        *e = EditorFolders { path: Some(path), list, changed: false };
    }
}

pub fn save_editor_folders() {
    let Ok(mut e) = EDITOR.lock() else { return };
    let (Some(path), true) = (e.path.clone(), e.changed) else { return };
    let Ok(text) = serde_json::to_string(&e.list) else { return };
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, text).is_ok() && fs::rename(&tmp, &path).is_ok() {
        e.changed = false;
    }
}

/// Notes a folder an editor has open. Home, the folders above it, Documents, Desktop and Downloads hold many projects,
/// and tool folders hold none, so opening one of them names no project.
pub fn note_editor_folder(folder: &Path) {
    let known = EDITOR.lock().is_ok_and(|e| e.list.iter().any(|f| f == folder));
    if !known && one_project(folder, &holders()) && !tool_folder(folder) && !folder.join(".git").exists() {
        remember(folder);
    }
}

fn remember(folder: &Path) {
    let Ok(mut e) = EDITOR.lock() else { return };
    if e.list.iter().any(|f| f == folder) {
        return;
    }
    e.list.push(folder.to_path_buf());
    if e.list.len() > MAX_EDITOR_FOLDERS {
        e.list.remove(0);
    }
    e.changed = true;
}

// Linux knows Documents and the rest only when its user-dirs file names them, and Windows may move them to OneDrive.
fn holders() -> Vec<PathBuf> {
    let home = dirs::home_dir();
    let named = ["Documents", "Desktop", "Downloads"].into_iter().filter_map(|d| Some(home.as_ref()?.join(d)));
    [home.clone(), dirs::document_dir(), dirs::desktop_dir(), dirs::download_dir()].into_iter().flatten().chain(named).collect()
}

fn one_project(folder: &Path, holders: &[PathBuf]) -> bool {
    folder.file_name().is_some() && !holders.iter().any(|h| under(h, folder))
}

/// For a file an agent changed in a folder with no project: the folder right inside home, Documents, Desktop or Downloads
/// that holds it, the way a folder right inside ~/Projects is one. None for a file directly in one of them or in a hidden
/// or tool folder.
pub fn loose_project(dir: &Path) -> Option<Project> {
    let root = loose_root(dir, &holders())?;
    if tool_folder(&root) || (cfg!(target_os = "macos") && root.file_name()? == "Library") {
        return None;
    }
    Some(Project { id: root.file_name()?.to_string_lossy().into_owned(), root })
}

fn loose_root(dir: &Path, holders: &[PathBuf]) -> Option<PathBuf> {
    let holder = holders.iter().filter(|h| under(dir, h)).max_by_key(|h| h.components().count())?;
    let depth = holder.components().count() + 1;
    if dir.components().count() < depth {
        return None;
    }
    let root: PathBuf = dir.components().take(depth).collect();
    (!root.file_name()?.to_string_lossy().starts_with('.')).then_some(root)
}

pub fn origin_url(config: &str) -> Option<String> {
    let mut in_origin = false;
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            let name: Vec<&str> = line.trim_matches(|c| c == '[' || c == ']').split_whitespace().collect();
            in_origin = name == ["remote", "\"origin\""];
        } else if in_origin {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == "url" {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

pub fn normalize_remote(url: &str) -> Option<String> {
    let url = url.trim();
    let path = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/').map(|(_, p)| p)?,
        None => match url.split_once(':') {
            Some((_, p)) => p,
            None => url,
        },
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty() && *p != "..").collect();
    match parts.as_slice() {
        [] => None,
        [one] => Some(one.to_string()),
        [.., owner, repo] => Some(format!("{owner}/{repo}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_installs_are_not_own_folders() {
        let home = Path::new("/home/ada");
        assert!(in_home(Path::new("/home/ada/Projects/game"), home));
        assert!(in_home(Path::new("/home/ada/game"), home));
        assert!(!in_home(Path::new("/home/ada/.nvm"), home));
        assert!(!in_home(Path::new("/home/ada/.local/share/tool"), home));
        assert!(!in_home(Path::new("/opt/homebrew"), home));
        assert!(!in_home(Path::new("/home/adam/game"), home));
    }

    #[test]
    fn a_home_kept_in_git_is_no_project_and_its_folders_are_plain_folders() {
        let home = std::env::temp_dir().join(format!("kairos-home-repo-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        for dir in [".git", "Projects/game/src", "notes", "site/.git"] {
            fs::create_dir_all(home.join(dir)).unwrap();
        }
        let at = |p: &str| project_in(&home.join(p), Some(&home), |_| None).map(|p| (p.id, p.root));
        assert_eq!(at("Projects/game/src"), Some(("game".into(), home.join("Projects/game"))));
        assert_eq!(at("site"), Some(("site".into(), home.join("site"))), "a repo of its own is still its own project");
        assert_eq!(at("notes"), None);
        assert_eq!(at(""), None);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn tool_folders_are_hidden_temp_and_install_folders() {
        let homes = [PathBuf::from("/home/ada")];
        let roots = ["/tmp", "/var/folders/xy", "/opt", "/usr", "/home/ada/AppData"].map(PathBuf::from);
        let tool = |p: &str| tool_folder_in(Path::new(p), &homes, &roots);
        assert!(tool("/home/ada/.vim/plugged/vim-wakatime"));
        assert!(tool("/home/ada/Projects/.cache/x"));
        assert!(tool("/tmp/bunx-1000-shadcn/node_modules/shadcn"));
        assert!(tool("/var/folders/xy/T/download"));
        assert!(tool("/opt/homebrew"));
        assert!(tool("/usr/local/Homebrew"));
        assert!(tool("/home/ada/AppData/Local/tool"));
        assert!(!tool("/home/ada/Projects/game"));
        assert!(!tool("/home/ada/game"));
        assert!(!tool("/Volumes/USB/app"));
        assert!(!tool("/mnt/data/app"));
        assert!(!tool("/home/adam/.hidden"));
        assert!(!tool("/tmpfiles/app"));
    }

    #[test]
    fn a_folder_an_editor_has_open_is_a_project_after_git_and_marker_files() {
        let base = std::env::temp_dir().join(format!("kairos-editor-folders-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let home = base.join("home");
        for dir in ["Documents/mygame/src", "Projects/school/site", "Projects/marked/app", "Projects/foo", "repo/.git", "repo/web", "loose"] {
            fs::create_dir_all(home.join(dir)).unwrap();
        }
        fs::write(home.join("Projects/marked/Cargo.toml"), "").unwrap();
        let outside = base.join("D/code/tool");
        fs::create_dir_all(&outside).unwrap();
        let open = [
            home.join("Documents/mygame"),
            home.join("Projects"),
            home.join("Projects/school/site"),
            home.join("Projects/marked/app"),
            home.join("repo/web"),
            outside.clone(),
        ];
        let at = |p: &Path| project_in(p, Some(&home), |s| opened_in_editor(s, &open)).map(|p| (p.id, p.root));
        assert_eq!(at(&home.join("Documents/mygame/src")), Some(("mygame".into(), home.join("Documents/mygame"))));
        assert_eq!(at(&home.join("Projects/school/site")), Some(("site".into(), home.join("Projects/school/site"))), "before the code folder rule");
        assert_eq!(at(&home.join("Projects/marked/app")), Some(("marked".into(), home.join("Projects/marked"))), "a marker file first");
        assert_eq!(at(&home.join("repo/web")), Some(("repo".into(), home.join("repo"))), "git first");
        assert_eq!(at(&home.join("Projects/foo")), Some(("foo".into(), home.join("Projects/foo"))), "the deeper folder");
        assert_eq!(at(&outside), Some(("tool".into(), outside.clone())), "outside home too");
        assert_eq!(at(&home.join("loose")), None);
        let holders = [home.clone(), home.join("Documents")];
        assert!(one_project(&home.join("Documents/mygame"), &holders));
        assert!(!one_project(&home.join("Documents"), &holders), "Documents holds many projects");
        assert!(!one_project(&home, &holders), "and home");
        assert!(!one_project(&base, &holders), "and a folder above home");
        assert!(!one_project(Path::new("/"), &holders));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn editor_folders_are_kept_on_disk() {
        let dir = std::env::temp_dir().join(format!("kairos-editor-saved-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("mygame")).unwrap();
        let path = dir.join("editor-folders.json");
        load_editor_folders(path.clone());
        remember(&dir.join("mygame"));
        remember(&dir.join("mygame"));
        save_editor_folders();
        assert_eq!(fs::read_to_string(&path).unwrap(), serde_json::to_string(&[dir.join("mygame")]).unwrap());
        load_editor_folders(path.clone());
        assert_eq!(project_of(&dir.join("mygame")).map(|p| p.id), Some("mygame".into()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_loose_folder_is_the_one_right_inside_home_documents_desktop_or_downloads() {
        let home = PathBuf::from("/home/ada");
        let holders = [home.clone(), home.join("Documents"), home.join("Desktop"), home.join("Downloads")];
        let root = |p: &str| loose_root(Path::new(p), &holders);
        assert_eq!(root("/home/ada/Documents/mygame/src"), Some(home.join("Documents/mygame")));
        assert_eq!(root("/home/ada/Documents/Default Project"), Some(home.join("Documents/Default Project")));
        assert_eq!(root("/home/ada/Desktop/game"), Some(home.join("Desktop/game")));
        assert_eq!(root("/home/ada/game/assets"), Some(home.join("game")));
        assert_eq!(root("/home/ada/Documents/school/mygame"), Some(home.join("Documents/school")), "a folder of folders");
        assert_eq!(root("/home/ada/Documents"), None, "a file right in Documents");
        assert_eq!(root("/home/ada"), None);
        assert_eq!(root("/home/ada/.config/tool"), None);
        assert_eq!(root("/srv/app"), None, "outside home");
        if let Some(home) = dirs::home_dir() {
            assert!(super::holders().contains(&home.join("Documents")), "even when the system names no Documents folder");
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_tool_folders_ignore_case() {
        let homes = [PathBuf::from("C:\\Users\\Ada")];
        let roots = [PathBuf::from("C:\\Users\\Ada\\AppData"), PathBuf::from("C:\\Program Files")];
        let tool = |p: &str| tool_folder_in(Path::new(p), &homes, &roots);
        assert!(tool("c:\\users\\ada\\appdata\\local\\tool"));
        assert!(tool("C:\\PROGRAM FILES\\Tool"));
        assert!(tool("C:\\Users\\Ada\\.cargo\\registry"));
        assert!(!tool("D:\\code\\app"));
        assert!(!tool("C:\\Users\\Ada\\Projects\\game"));
    }
}
