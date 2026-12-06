use super::{Result, SignerConfig, SignerError};
use std::{fs, path::Path};

pub(super) fn apply(config: &mut SignerConfig, executable: &Path) -> Result<()> {
    let parent = executable.parent().ok_or(SignerError::Config)?;
    let mut roots = vec![parent.to_path_buf(), parent.join("resources")];
    if parent.ends_with("Contents/MacOS") {
        roots.insert(0, parent.with_file_name("Resources"));
    } else if parent.file_name().is_some_and(|name| name == "bin") {
        let prefix = parent.parent().ok_or(SignerError::Config)?;
        roots.push(prefix.to_path_buf());
        roots.push(prefix.join("lib/qidu"));
        roots.push(prefix.join("lib/栖读"));
    }
    for root in roots {
        let signer = root.join("signer");
        match fs::symlink_metadata(&signer) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err(SignerError::Config),
            Ok(_) => {}
        }
        let java = signer.join(format!("java/bin/java{}", std::env::consts::EXE_SUFFIX));
        let jar = signer.join("signer-sidecar.jar");
        let needs_java = config.program == "java";
        let needs_jar = config.args == SignerConfig::default().args;
        if needs_java && signer.join("java").exists() {
            let metadata = java.metadata().map_err(|_| SignerError::Config)?;
            if !metadata.is_file() {
                return Err(SignerError::Config);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if metadata.permissions().mode() & 0o111 == 0 {
                    return Err(SignerError::Config);
                }
            }
            config.program = java.into_os_string();
        }
        if needs_jar {
            if !jar.is_file() {
                return Err(SignerError::Config);
            }
            config.args = vec!["-jar".into(), jar.into_os_string()];
        }
        return Ok(());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signer::{SignerConfig, SignerError};
    use std::{ffi::OsString, fs, path::Path};

    fn stage(root: &Path) {
        let java = root.join(format!(
            "signer/java/bin/java{}",
            std::env::consts::EXE_SUFFIX
        ));
        fs::create_dir_all(java.parent().unwrap()).unwrap();
        fs::write(&java, "java").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&java, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(root.join("signer/signer-sidecar.jar"), "jar").unwrap();
    }

    #[test]
    fn packaged_java_and_jar_are_absolute_and_shared_with_rollback() {
        let temp = tempfile::tempdir().unwrap();
        for (root, executables) in [
            (
                "app/Contents/Resources",
                vec![
                    "app/Contents/MacOS/qidu",
                    "app/Contents/Resources/bin/qidu-legacy",
                ],
            ),
            (
                "windows",
                vec!["windows/qidu.exe", "windows/bin/qidu-legacy.exe"],
            ),
            (
                "linux/usr/lib/qidu",
                vec!["linux/usr/bin/qidu", "linux/usr/lib/qidu/bin/qidu-legacy"],
            ),
        ] {
            let root = temp.path().join(root);
            stage(&root);
            for executable in executables {
                let mut config = SignerConfig::default();
                apply(&mut config, &temp.path().join(executable)).unwrap();
                assert_eq!(
                    config.program,
                    root.join(format!(
                        "signer/java/bin/java{}",
                        std::env::consts::EXE_SUFFIX
                    ))
                );
                assert_eq!(
                    config.args,
                    vec![
                        OsString::from("-jar"),
                        root.join("signer/signer-sidecar.jar").into_os_string()
                    ]
                );
            }
        }
    }

    #[test]
    fn explicit_executable_and_jar_are_preserved() {
        let temp = tempfile::tempdir().unwrap();
        stage(temp.path());
        let mut config = SignerConfig {
            program: "/custom/java".into(),
            args: vec!["-jar".into(), "/custom/signer.jar".into()],
            ..SignerConfig::default()
        };
        apply(&mut config, &temp.path().join("qidu")).unwrap();
        assert_eq!(config.program, "/custom/java");
        assert_eq!(config.args[1], "/custom/signer.jar");
    }

    #[test]
    fn external_jar_override_keeps_bundled_java() {
        let temp = tempfile::tempdir().unwrap();
        stage(temp.path());
        let mut config = SignerConfig {
            args: vec!["-jar".into(), "/custom/signer.jar".into()],
            ..SignerConfig::default()
        };
        apply(&mut config, &temp.path().join("qidu")).unwrap();
        assert_eq!(config.args[1], "/custom/signer.jar");
        assert!(Path::new(&config.program).starts_with(temp.path()));
    }

    #[test]
    fn absent_package_keeps_development_configuration() {
        let temp = tempfile::tempdir().unwrap();
        let mut config = SignerConfig::default();
        apply(&mut config, &temp.path().join("target/debug/qidu")).unwrap();
        assert_eq!(config.program, "java");
        assert_eq!(config.args, SignerConfig::default().args);
    }

    #[test]
    fn lightweight_bundle_uses_system_java_with_bundled_jar() {
        let temp = tempfile::tempdir().unwrap();
        let signer = temp.path().join("signer");
        fs::create_dir(&signer).unwrap();
        fs::write(signer.join("signer-sidecar.jar"), "jar").unwrap();
        let mut config = SignerConfig::default();
        apply(&mut config, &temp.path().join("qidu")).unwrap();
        assert_eq!(config.program, "java");
        assert_eq!(config.args[1], signer.join("signer-sidecar.jar"));
    }

    #[test]
    fn broken_bundled_java_does_not_fall_back_to_system_java() {
        let temp = tempfile::tempdir().unwrap();
        stage(temp.path());
        fs::remove_file(temp.path().join(format!(
            "signer/java/bin/java{}",
            std::env::consts::EXE_SUFFIX
        )))
        .unwrap();
        assert!(matches!(
            apply(&mut SignerConfig::default(), &temp.path().join("qidu")),
            Err(SignerError::Config)
        ));
    }

    #[test]
    fn incomplete_bundle_fails_instead_of_using_system_java() {
        let temp = tempfile::tempdir().unwrap();
        stage(temp.path());
        fs::remove_file(temp.path().join("signer/signer-sidecar.jar")).unwrap();
        assert!(matches!(
            apply(&mut SignerConfig::default(), &temp.path().join("qidu")),
            Err(SignerError::Config)
        ));
    }
}
