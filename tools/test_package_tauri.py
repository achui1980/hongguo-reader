import contextlib
import inspect
import io
import json
import shutil
import stat
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import package_linux
import package_macos
import package_tauri
import package_windows


class PackageTauriTests(unittest.TestCase):
    def test_build_tauri_signature_excludes_java_runtime(self):
        parameters = tuple(inspect.signature(package_tauri.build_tauri).parameters)
        self.assertEqual(parameters, ("root", "bundles", "release", "include_read_aloud"))
        self.assertFalse(hasattr(package_tauri, "package_java"))

    def test_repeated_build_replaces_read_only_runtime_resources(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            tauri = root / "desktop/src-tauri"
            tauri.mkdir(parents=True)
            suffix = ".exe" if sys.platform == "win32" else ""
            legacy = root / "target/release" / f"hongguo-reader-demo{suffix}"
            legacy.parent.mkdir(parents=True)
            legacy.write_bytes(b"legacy")

            def stage_read_aloud(resources):
                license_file = resources / "read-aloud/_internal/LICENSE"
                license_file.parent.mkdir(parents=True)
                license_file.write_text("license")
                license_file.chmod(stat.S_IREAD)

            def execute(command, **kwargs):
                if "--config" in command:
                    mappings = json.loads(command[command.index("--config") + 1])["bundle"]["resources"]
                    for source, target in mappings.items():
                        destination = tauri / "target/release" / target
                        destination.parent.mkdir(parents=True, exist_ok=True)
                        shutil.copy2(tauri / source, destination)

            with (
                patch.object(package_tauri.subprocess, "run", side_effect=execute),
                patch.object(package_tauri, "package_read_aloud", side_effect=stage_read_aloud),
            ):
                package_tauri.build_tauri(root, "app", True)
                package_tauri.build_tauri(root, "app", True)
            self.assertEqual((tauri / "target/release/read-aloud/_internal/LICENSE").read_text(), "license")
            self.assertEqual((tauri / "target/release/bin/read-aloud/_internal/LICENSE").read_text(), "license")

    def test_release_build_stages_legacy_without_signer_and_cleans_staging(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            desktop = root / "desktop"
            tauri = desktop / "src-tauri"
            tauri.mkdir(parents=True)
            suffix = ".exe" if sys.platform == "win32" else ""
            legacy = root / "target/release" / f"hongguo-reader-demo{suffix}"
            legacy.parent.mkdir(parents=True)
            legacy.write_bytes(b"legacy-binary")

            def stage_read_aloud(resources):
                (resources / "read-aloud/_internal").mkdir(parents=True)
                (resources / f"read-aloud/qidu-edge-tts{suffix}").write_bytes(b"helper")
                (resources / "read-aloud/_internal/libpython3.12.dylib").write_bytes(b"runtime")

            with (
                patch.object(package_tauri.subprocess, "run") as run,
                patch.object(package_tauri, "package_read_aloud", side_effect=stage_read_aloud),
            ):
                output = package_tauri.build_tauri(root, "nsis", True)

            self.assertEqual(output, tauri / "target/release/bundle")
            self.assertEqual(run.call_args_list[0].args[0], ["npm", "ci"])
            self.assertEqual(
                run.call_args_list[1].args[0],
                ["cargo", "build", "--locked", "--bin", "hongguo-reader-demo", "--release"],
            )
            package_command = run.call_args_list[2].args[0]
            self.assertEqual(package_command[:7], ["npm", "run", "tauri", "--", "build", "--bundles", "nsis"])
            resource_root = "target/qidu-package-resources"
            config = json.loads(package_command[package_command.index("--config") + 1])
            self.assertEqual(
                config,
                {"bundle": {"resources": {
                    f"{resource_root}/qidu-legacy{suffix}": f"bin/qidu-legacy{suffix}",
                    f"{resource_root}/read-aloud/qidu-edge-tts{suffix}": f"read-aloud/qidu-edge-tts{suffix}",
                    f"{resource_root}/read-aloud/_internal/libpython3.12.dylib": "read-aloud/_internal/libpython3.12.dylib",
                    f"{resource_root}/legacy-read-aloud/qidu-edge-tts{suffix}": f"bin/read-aloud/qidu-edge-tts{suffix}",
                    f"{resource_root}/legacy-read-aloud/_internal/libpython3.12.dylib": "bin/read-aloud/_internal/libpython3.12.dylib",
                }}},
            )
            self.assertFalse(any("signer" in path for path in config["bundle"]["resources"].values()))
            self.assertTrue(all(call.kwargs["check"] for call in run.call_args_list))
            self.assertFalse((tauri / "target/qidu-package-resources").exists())

    def test_debug_build_passes_debug_to_tauri_and_refuses_existing_staging(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            desktop = root / "desktop"
            tauri = desktop / "src-tauri"
            staging = tauri / "target/qidu-package-resources"
            staging.mkdir(parents=True)
            with patch.object(package_tauri.subprocess, "run") as run:
                with self.assertRaises(FileExistsError):
                    package_tauri.build_tauri(root, "app", False)
            run.assert_not_called()
            staging.rmdir()
            suffix = ".exe" if sys.platform == "win32" else ""
            (root / "target/debug").mkdir(parents=True)
            (root / "target/debug" / f"hongguo-reader-demo{suffix}").write_bytes(b"legacy")
            with patch.object(package_tauri.subprocess, "run") as run:
                package_tauri.build_tauri(root, "app", False, include_read_aloud=False)
            package_command = run.call_args_list[2].args[0]
            self.assertEqual(package_command[:8], ["npm", "run", "tauri", "--", "build", "--bundles", "app", "--debug"])
            self.assertEqual(
                json.loads(package_command[package_command.index("--config") + 1]),
                {"bundle": {"resources": {
                    f"target/qidu-package-resources/qidu-legacy{suffix}": f"bin/qidu-legacy{suffix}",
                }}},
            )

    def test_package_macos_builds_without_java_runtime_argument(self):
        with (
            patch.object(sys, "argv", ["package_macos.py", "--java-runtime", "bundled"]),
            patch.object(package_macos, "build_tauri") as rejected_build,
            patch.object(package_macos.subprocess, "run"),
            contextlib.redirect_stderr(io.StringIO()),
        ):
            with self.assertRaises(SystemExit) as cm:
                package_macos.main()
            self.assertEqual(cm.exception.code, 2)
            rejected_build.assert_not_called()

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            bundle = root / "desktop/src-tauri/target/release/bundle"
            app = bundle / "macos/栖读.app"
            app.mkdir(parents=True)
            fake_script = root / "tools/package_macos.py"
            fake_script.parent.mkdir(parents=True)
            fake_script.write_text("")
            with (
                patch.object(package_macos, "__file__", str(fake_script)),
                patch.object(package_macos.sys, "platform", "darwin"),
                patch.object(sys, "argv", ["package_macos.py", "--release", "--bundles", "app"]),
                patch.object(package_macos, "build_tauri", return_value=bundle) as build,
                patch.object(package_macos.subprocess, "run") as run,
                contextlib.redirect_stdout(io.StringIO()),
            ):
                package_macos.main()
            build.assert_called_once_with(root.resolve(), "app", True)
            self.assertEqual(run.call_count, 2)

    def test_package_windows_copies_single_installer_to_qidu_windows(self):
        with (
            patch.object(package_windows.sys, "platform", "win32"),
            patch.object(sys, "argv", ["package_windows.py", "--java-runtime", "bundled"]),
            patch.object(package_windows, "build_tauri") as rejected_build,
            contextlib.redirect_stderr(io.StringIO()),
        ):
            with self.assertRaises(SystemExit) as cm:
                package_windows.main()
            self.assertEqual(cm.exception.code, 2)
            rejected_build.assert_not_called()

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            bundle = root / "desktop/src-tauri/target/release/bundle"
            installer = bundle / "nsis/qidu_0.1.0_x64-setup.exe"
            installer.parent.mkdir(parents=True)
            installer.write_bytes(b"installer")
            fake_script = root / "tools/package_windows.py"
            fake_script.parent.mkdir(parents=True)
            fake_script.write_text("")
            with (
                patch.object(package_windows, "__file__", str(fake_script)),
                patch.object(package_windows.sys, "platform", "win32"),
                patch.object(sys, "argv", ["package_windows.py", "--release"]),
                patch.object(package_windows, "build_tauri", return_value=bundle) as build,
                contextlib.redirect_stdout(io.StringIO()),
            ):
                package_windows.main()
            build.assert_called_once_with(root, "nsis", True)
            copied = root / "target/bundle/qidu-windows/qidu_0.1.0_x64-setup.exe"
            self.assertEqual(copied.read_bytes(), b"installer")

    def test_package_linux_writes_single_arch_archive(self):
        with (
            patch.object(package_linux.sys, "platform", "linux"),
            patch.object(sys, "argv", ["package_linux.py", "--java-runtime", "bundled"]),
            patch.object(package_linux, "build_tauri") as rejected_build,
            contextlib.redirect_stderr(io.StringIO()),
        ):
            with self.assertRaises(SystemExit) as cm:
                package_linux.main()
            self.assertEqual(cm.exception.code, 2)
            rejected_build.assert_not_called()

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            bundle = root / "desktop/src-tauri/target/release/bundle"
            deb = bundle / "deb/qidu_0.1.0_amd64.deb"
            deb.parent.mkdir(parents=True)
            deb.write_bytes(b"deb-package")
            fake_script = root / "tools/package_linux.py"
            fake_script.parent.mkdir(parents=True)
            fake_script.write_text("")
            with (
                patch.object(package_linux, "__file__", str(fake_script)),
                patch.object(package_linux.sys, "platform", "linux"),
                patch.object(package_linux.platform, "machine", return_value="x86_64"),
                patch.object(sys, "argv", ["package_linux.py"]),
                patch.object(package_linux, "build_tauri", return_value=bundle) as build,
                contextlib.redirect_stdout(io.StringIO()),
            ):
                package_linux.main()
            build.assert_called_once_with(root, "deb", True, include_read_aloud=False)
            archive = root / "target/bundle/qidu-linux-x86_64.tar.gz"
            self.assertTrue(archive.is_file())
            with tarfile.open(archive, "r:gz") as tar:
                self.assertEqual(tar.getnames(), ["qidu-linux/qidu.deb"])


if __name__ == "__main__":
    unittest.main()
