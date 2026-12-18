import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import package_java


class PackageJavaTests(unittest.TestCase):
    def test_system_variant_bundles_jar_without_jlink(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            resources = root / "resources"
            resources.mkdir()
            suffix = ".exe" if sys.platform == "win32" else ""
            jdk = root / "jdk"
            java = jdk / "bin" / f"java{suffix}"
            java.parent.mkdir(parents=True)
            java.touch()
            jar = root / "sidecar/target/signer-sidecar-0.1.0.jar"
            jar.parent.mkdir(parents=True)
            jar.write_bytes(b"signer")

            def execute(command, **kwargs):
                if "-version" in command:
                    return subprocess.CompletedProcess(command, 0, "", 'openjdk version "21.0.8"')
                return subprocess.CompletedProcess(command, 0, "", "")

            with patch.dict(os.environ, {"JAVA_HOME": str(jdk)}), patch.object(package_java.subprocess, "run", side_effect=execute) as run:
                package_java.package_java(root, resources, include_runtime=False)
            self.assertEqual((resources / "signer/signer-sidecar.jar").read_bytes(), b"signer")
            self.assertFalse((resources / "signer/java").exists())
            self.assertFalse(any(Path(call.args[0][0]).stem in ("jlink", "jdeps") for call in run.call_args_list))

    def test_build_links_analyzed_modules_and_retains_runtime_licenses(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            resources = root / "resources"
            resources.mkdir()
            jdk = root / "jdk"
            suffix = ".exe" if sys.platform == "win32" else ""
            for name in ("java", "jdeps", "jlink"):
                path = jdk / "bin" / f"{name}{suffix}"
                path.parent.mkdir(parents=True, exist_ok=True)
                path.touch()
            jar = root / "sidecar/target/signer-sidecar-0.1.0.jar"
            jar.parent.mkdir(parents=True)
            jar.write_bytes(b"signer")

            def execute(command, **kwargs):
                if Path(command[0]).stem == "jlink":
                    output = Path(command[command.index("--output") + 1])
                    (output / "bin").mkdir(parents=True)
                    (output / "bin" / f"java{suffix}").write_bytes(b"runtime")
                    (output / "legal/java.base").mkdir(parents=True)
                    (output / "legal/java.base/LICENSE").write_text("OpenJDK license")
                stdout = ""
                stderr = ""
                if "--missing-deps" in command:
                    stdout = ""
                elif "--print-module-deps" in command:
                    stdout = "java.base,java.desktop,java.sql\n"
                elif "-version" in command:
                    stderr = 'openjdk version "21.0.8"\n'
                elif "-jar" in command:
                    stdout = json.dumps({"id": "package-probe", "error": {"kind": "init", "message": "init failed"}}) + "\n"
                    return subprocess.CompletedProcess(command, 1, stdout, stderr)
                return subprocess.CompletedProcess(command, 0, stdout, stderr)

            with patch.dict(os.environ, {"JAVA_HOME": str(jdk)}), patch.object(package_java.subprocess, "run", side_effect=execute) as run:
                package_java.package_java(root, resources)
            commands = [call.args[0] for call in run.call_args_list]
            link = next(command for command in commands if Path(command[0]).stem == "jlink")
            modules = set(link[link.index("--add-modules") + 1].split(","))
            self.assertTrue({"java.base", "java.desktop", "java.sql", "jdk.unsupported", "jdk.crypto.ec"}.issubset(modules))
            self.assertNotIn("--strip-native-commands", link)
            self.assertEqual((resources / "signer/signer-sidecar.jar").read_bytes(), b"signer")
            self.assertTrue((resources / "signer/java/legal/java.base/LICENSE").is_file())
            self.assertTrue(all(call.kwargs.get("check", True) for call in run.call_args_list if "-jar" not in call.args[0]))

    def test_missing_dependencies_are_checked_against_explicit_optional_integrations(self):
        jar = Path("signer.jar")
        known = "signer.jar -> not found\n   com.alibaba.fastjson.serializer.JodaCodec -> org.joda.time.DateTime not found\n"
        unknown = known + "   local.hongguo.SignerMain -> required.Library not found\n"
        with patch.object(package_java.subprocess, "run", side_effect=[
            subprocess.CompletedProcess([], 0, known, ""),
            subprocess.CompletedProcess([], 0, "java.base\n", ""),
        ]):
            self.assertIn("java.base", package_java.module_dependencies(Path("jdeps"), jar))
        with patch.object(package_java.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, unknown, "")):
            with self.assertRaisesRegex(RuntimeError, "required.Library"):
                package_java.module_dependencies(Path("jdeps"), jar)

    def test_wrong_jdk_fails_before_building_or_staging(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            java = root / "jdk/bin" / ("java.exe" if sys.platform == "win32" else "java")
            java.parent.mkdir(parents=True)
            java.touch()
            with patch.dict(os.environ, {"JAVA_HOME": str(root / "jdk")}), patch.object(
                package_java.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, "", 'openjdk version "17.0.1"')
            ) as run:
                with self.assertRaisesRegex(RuntimeError, "Java 21"):
                    package_java.package_java(root, root / "resources")
            self.assertEqual(run.call_count, 1)
            self.assertFalse((root / "resources/signer").exists())

    def test_existing_signer_staging_is_never_overwritten(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "resources/signer").mkdir(parents=True)
            with patch.object(package_java.subprocess, "run") as run:
                with self.assertRaises(FileExistsError):
                    package_java.package_java(root, root / "resources")
            run.assert_not_called()


if __name__ == "__main__":
    unittest.main()
