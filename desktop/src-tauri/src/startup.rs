use std::path::PathBuf;

use crate::local_reader::PreviewLibrary;

pub fn open(
    preview: Option<PathBuf>,
    legacy: Option<PathBuf>,
    other_active: &[PathBuf],
) -> Result<PreviewLibrary, String> {
    if let Some(preview) = preview {
        // Explicit overrides are for isolated development/acceptance runs only.
        let active = legacy
            .into_iter()
            .chain(other_active.iter().cloned())
            .collect::<Vec<_>>();
        return PreviewLibrary::open(Some(&preview), &active);
    }
    let root = legacy.ok_or("无法确定本地数据目录")?;
    std::fs::create_dir_all(&root).map_err(|error| format!("无法打开本地书库：{error}"))?;
    // Match src/main.rs: normal launches reuse the existing data and runtime paths.
    PreviewLibrary::open(Some(&root), &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_launch_reuses_the_existing_library_without_copying_or_rewriting() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let bytes = br#"{
          "books":[{"book":{"book_id":"100","book_name":"Existing book","author":"Writer"},
            "pinned":true,"position":{"item_id":"10","chapter_title":"Chapter 1","scroll":40,"text_anchor":[3,0.5]},
            "group":"Keep this"}],
          "settings":{"font_size":24,"night":true,"ai":{"model":"keep"}},
          "reading_stats":{"2026-11-30":{"100":{"title":"Existing book","totals":{"reading_ms":60000,"listening_ms":0}}}},
          "future_extension":{"keep":true}
        }"#;
        std::fs::write(root.join("library.json"), bytes).unwrap();
        std::fs::write(root.join("runtime.json"), b"{}").unwrap();
        std::fs::write(root.join("identity.json"), b"unchanged identity").unwrap();

        let app = open(None, Some(root.into()), &[]).unwrap();
        assert_eq!(app.root, Some(root.canonicalize().unwrap()));
        let shelf = app.shelf().unwrap();
        assert!(shelf.writable);
        assert_eq!(shelf.books[0].id, "100");
        assert_eq!(
            shelf.books[0].position.as_ref().unwrap().text_anchor,
            Some((3, 0.5))
        );
        assert_eq!(shelf.settings.font_size, 24.0);
        assert!(shelf.settings.night);
        assert_eq!(std::fs::read(root.join("library.json")).unwrap(), bytes);
        assert_eq!(
            std::fs::read(root.join("identity.json")).unwrap(),
            b"unchanged identity"
        );
        assert!(!root.join("preview-backups").exists());
    }

    #[test]
    fn first_launch_creates_only_the_default_directory_and_reports_missing_or_invalid_roots() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("first-launch");
        let app = open(None, Some(root.clone()), &[]).unwrap();
        assert_eq!(app.root, Some(root.canonicalize().unwrap_or(root.clone())));
        assert!(app.shelf().unwrap().writable);
        assert!(app.shelf().unwrap().books.is_empty());
        assert!(!root.join("library.json").exists());
        drop(app);

        assert!(open(None, None, &[]).is_err());
        let file = directory.path().join("not-a-directory");
        std::fs::write(&file, b"keep").unwrap();
        assert!(open(None, Some(file.clone()), &[]).is_err());
        assert_eq!(std::fs::read(file).unwrap(), b"keep");
    }

    #[test]
    fn explicit_test_directory_takes_precedence_and_never_silently_falls_back() {
        let directory = tempfile::tempdir().unwrap();
        let active = directory.path().join("active");
        let copied = directory.path().join("copied");
        std::fs::create_dir(&active).unwrap();
        std::fs::create_dir(&copied).unwrap();
        std::fs::write(active.join("library.json"), b"{}").unwrap();
        let app = open(Some(copied.clone()), Some(active.clone()), &[]).unwrap();
        assert_eq!(app.root, Some(copied.canonicalize().unwrap()));
        assert!(
            open(
                Some(directory.path().join("missing")),
                Some(active.clone()),
                &[]
            )
            .is_err()
        );
        assert!(open(Some(active.clone()), Some(active.clone()), &[]).is_err());
        assert_eq!(std::fs::read(active.join("library.json")).unwrap(), b"{}");
        assert!(!active.join(".qidu-preview.lock").exists());
    }

    #[test]
    fn test_override_cannot_select_another_protected_library() {
        let directory = tempfile::tempdir().unwrap();
        let legacy = directory.path().join("default-library");
        let custom = directory.path().join("custom-library");
        std::fs::create_dir(&legacy).unwrap();
        std::fs::create_dir(&custom).unwrap();
        assert!(open(Some(legacy.clone()), Some(custom), &[legacy.clone()]).is_err());
        assert!(!legacy.join(".qidu-preview.lock").exists());
    }
}
