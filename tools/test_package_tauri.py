import json
import shutil
import stat
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import package_tauri


class PackageTauriTests(unittest.TestCase):
    def test_repeated_build_replaces_read_only_runtime_resources(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            tauri = root / "desktop/src-tauri"
            tauri.mkdir(parents=True)
            suffix = ".exe" if sys.platform == "win32" else ""
            legacy = root / "target/release" / f"hongguo-reader-demo{suffix}"
            legacy.parent.mkdir(parents=True)
            legacy.write_bytes(b"legacy")

            def stage_java(_, resources, include_runtime=True):
                license_file = resources / "signer/java/legal/java.base/LICENSE"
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

            with patch.object(package_tauri.subprocess, "run", side_effect=execute), patch.object(
                package_tauri, "package_java", side_effect=stage_java
            ):
                package_tauri.build_tauri(root, "app", True, include_read_aloud=False)
                package_tauri.build_tauri(root, "app", True, include_read_aloud=False)
            self.assertEqual((tauri / "target/release/signer/java/legal/java.base/LICENSE").read_text(), "license")

    def test_system_variant_maps_jar_without_runtime(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            tauri = root / "desktop/src-tauri"
            tauri.mkdir(parents=True)
            suffix = ".exe" if sys.platform == "win32" else ""
            legacy = root / "target/release" / f"hongguo-reader-demo{suffix}"
            legacy.parent.mkdir(parents=True)
            legacy.write_bytes(b"legacy")

            def stage_java(_, resources, include_runtime=True):
                self.assertFalse(include_runtime)
                (resources / "signer").mkdir()
                (resources / "signer/signer-sidecar.jar").write_bytes(b"jar")

            with patch.object(package_tauri.subprocess, "run") as run, patch.object(package_tauri, "package_java", side_effect=stage_java):
                package_tauri.build_tauri(root, "app", True, include_read_aloud=False, include_java_runtime=False)
            command = run.call_args_list[-1].args[0]
            resources = json.loads(command[command.index("--config") + 1])["bundle"]["resources"]
            self.assertIn("signer/signer-sidecar.jar", resources.values())
            self.assertFalse(any(path.startswith("signer/java/") for path in resources.values()))

    def test_release_build_stages_legacy_and_runs_tauri_bundle_then_cleans_staging(self):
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

            def stage_java(_, resources, include_runtime=True):
                self.assertTrue(include_runtime)
                (resources / "signer/java/bin").mkdir(parents=True)
                (resources / f"signer/java/bin/java{suffix}").write_bytes(b"java")
                (resources / "signer/signer-sidecar.jar").write_bytes(b"jar")

            with (
                patch.object(package_tauri.subprocess, "run") as run,
                patch.object(package_tauri, "package_read_aloud", side_effect=stage_read_aloud),
                patch.object(package_tauri, "package_java", side_effect=stage_java, create=True) as java,
            ):
                output = package_tauri.build_tauri(root, "nsis", True)

            java.assert_called_once_with(root, tauri / "target/qidu-package-resources", include_runtime=True)
            self.assertEqual(output, tauri / "target/release/bundle")
            self.assertEqual(run.call_args_list[0].args[0], ["npm", "ci"])
            self.assertEqual(
                run.call_args_list[1].args[0],
                ["cargo", "build", "--locked", "--bin", "hongguo-reader-demo", "--release"],
            )
            package_command = run.call_args_list[2].args[0]
            self.assertEqual(package_command[:7], ["npm", "run", "tauri", "--", "build", "--bundles", "nsis"])
            resource_root = "target/qidu-package-resources"
            self.assertEqual(
                json.loads(package_command[package_command.index("--config") + 1]),
                {"bundle": {"resources": {
                    f"{resource_root}/qidu-legacy{suffix}": f"bin/qidu-legacy{suffix}",
                    f"{resource_root}/read-aloud/qidu-edge-tts{suffix}": f"read-aloud/qidu-edge-tts{suffix}",
                    f"{resource_root}/read-aloud/_internal/libpython3.12.dylib": "read-aloud/_internal/libpython3.12.dylib",
                    f"{resource_root}/legacy-read-aloud/qidu-edge-tts{suffix}": f"bin/read-aloud/qidu-edge-tts{suffix}",
                    f"{resource_root}/legacy-read-aloud/_internal/libpython3.12.dylib": "bin/read-aloud/_internal/libpython3.12.dylib",
                    f"{resource_root}/signer/java/bin/java{suffix}": f"signer/java/bin/java{suffix}",
                    f"{resource_root}/signer/signer-sidecar.jar": "signer/signer-sidecar.jar",
                }}},
            )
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
            with patch.object(package_tauri.subprocess, "run") as run, patch.object(package_tauri, "package_java", create=True):
                package_tauri.build_tauri(root, "app", False, include_read_aloud=False)
            package_command = run.call_args_list[2].args[0]
            self.assertEqual(package_command[:8], ["npm", "run", "tauri", "--", "build", "--bundles", "app", "--debug"])
            self.assertEqual(
                json.loads(package_command[package_command.index("--config") + 1]),
                {"bundle": {"resources": {
                    f"target/qidu-package-resources/qidu-legacy{suffix}": f"bin/qidu-legacy{suffix}",
                }}},
            )


if __name__ == "__main__":
    unittest.main()
