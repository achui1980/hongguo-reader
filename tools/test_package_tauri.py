import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import package_tauri


class PackageTauriTests(unittest.TestCase):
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
            self.assertEqual(
                json.loads(package_command[package_command.index("--config") + 1]),
                {"bundle": {"resources": {
                    f"{resource_root}/qidu-legacy{suffix}": f"bin/qidu-legacy{suffix}",
                    f"{resource_root}/read-aloud/qidu-edge-tts{suffix}": f"read-aloud/qidu-edge-tts{suffix}",
                    f"{resource_root}/read-aloud/_internal/libpython3.12.dylib": "read-aloud/_internal/libpython3.12.dylib",
                    f"{resource_root}/legacy-read-aloud/qidu-edge-tts{suffix}": f"bin/read-aloud/qidu-edge-tts{suffix}",
                    f"{resource_root}/legacy-read-aloud/_internal/libpython3.12.dylib": "bin/read-aloud/_internal/libpython3.12.dylib",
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


if __name__ == "__main__":
    unittest.main()
