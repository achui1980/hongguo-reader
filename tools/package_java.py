"""Build a Java 21 runtime and public signer JAR; never copy private assets."""

import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile


def module_dependencies(jdeps: Path, jar: Path) -> set[str]:
    arguments = [str(jdeps), "--multi-release", "21"]
    missing = subprocess.run(
        [*arguments, "--missing-deps", str(jar)],
        check=True, capture_output=True, text=True,
    )
    optional = [
        (r"com\.alibaba\.fastjson\.serializer\.GuavaCodec", r"com\.google\.common\.collect\..+"),
        (r"com\.alibaba\.fastjson\.serializer\.JodaCodec", r"org\.joda\.time\..+"),
        (r"com\.alibaba\.fastjson\.support\..+",
         r"(?:javax\.(?:annotation|ws\.rs|money|servlet)|org\.(?:glassfish\.jersey|javamoney\.moneta|springframework|apache\.commons\.logging)|okhttp3|retrofit2|springfox)\..+"),
        (r"net\.dongliu\.apk\.parser\..+", r"javax\.annotation\.(?:Nullable|Nonnull)"),
        (r"net\.dongliu\.apk\.parser\.parser\.BCCertificateParser", r"org\.bouncycastle\..+"),
    ]
    count = 0
    for line in missing.stdout.splitlines():
        if not line.strip() or line.strip() == f"{jar.name} -> not found":
            continue
        match = re.fullmatch(r"\s*(\S+)\s+->\s+(\S+)\s+not found\s*", line)
        if not match or not any(
            re.fullmatch(source, match[1]) and re.fullmatch(target, match[2])
            for source, target in optional
        ):
            raise RuntimeError(f"unresolved signer dependency: {line.strip()}")
        count += 1
    if count:
        print(f"jdeps: checked {count} optional adapter/annotation references; no unknown missing dependencies.")
    result = subprocess.run(
        [*arguments, "--print-module-deps", "--ignore-missing-deps", str(jar)],
        check=True, capture_output=True, text=True,
    )
    modules = result.stdout.strip()
    if not re.fullmatch(r"[a-z][a-z0-9.]*(?:,[a-z][a-z0-9.]*)*", modules):
        raise RuntimeError("jdeps did not return a valid module list")
    # JNA uses Unsafe reflectively; EC providers are loaded through services.
    return set(modules.split(",")) | {"jdk.unsupported", "jdk.crypto.ec"}


def package_java(root: Path, resources: Path, include_runtime: bool = True):
    destination = resources / "signer"
    if destination.exists():
        raise FileExistsError(f"refusing to overwrite staged signer: {destination}")
    suffix = ".exe" if sys.platform == "win32" else ""
    if home := os.environ.get("JAVA_HOME"):
        jdk = Path(home).resolve()
    else:
        jlink = shutil.which("jlink")
        if not jlink:
            raise RuntimeError("Java 21 JDK with jlink is required on the build machine")
        jdk = Path(jlink).resolve().parent.parent
    java = jdk / "bin" / f"java{suffix}"
    version = subprocess.run([str(java), "-version"], check=True, capture_output=True, text=True)
    if not re.search(r'\bversion "21(?:[."]|-)', version.stderr + version.stdout):
        raise RuntimeError("Java 21 JDK is required to build the bundled runtime")
    subprocess.run(
        [shutil.which("mvn") or "mvn", "-B", "-q", "-f", str(root / "sidecar/pom.xml"), "package"],
        cwd=root, check=True,
    )
    jar = root / "sidecar/target/signer-sidecar-0.1.0.jar"
    if not jar.is_file():
        raise FileNotFoundError(f"Maven did not produce the signer JAR: {jar}")
    if not include_runtime:
        destination.mkdir(parents=True)
        shutil.copy2(jar, destination / "signer-sidecar.jar")
        return
    modules = module_dependencies(jdk / "bin" / f"jdeps{suffix}", jar)
    with tempfile.TemporaryDirectory(prefix="qidu-java-") as temporary:
        staged = Path(temporary) / "signer"
        staged.mkdir()
        image = staged / "java"
        subprocess.run([
            str(jdk / "bin" / f"jlink{suffix}"),
            "--module-path", str(jdk / "jmods"),
            "--add-modules", ",".join(sorted(modules)),
            "--strip-debug", "--no-header-files", "--no-man-pages",
            "--compress=zip-6", "--output", str(image),
        ], check=True)
        shutil.copy2(jar, staged / "signer-sidecar.jar")
        environment = {
            key: value for key, value in os.environ.items()
            if not key.startswith("HG_") and key not in {
                "JAVA_HOME", "SDKMAN_DIR", "JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS",
                "JDK_JAVA_OPTIONS", "CLASSPATH",
            }
        }
        runtime = image / "bin" / f"java{suffix}"
        subprocess.run([str(runtime), "-version"], env=environment, check=True, capture_output=True)
        probe = subprocess.run(
            [str(runtime), "-jar", str(staged / "signer-sidecar.jar")],
            input=json.dumps({"id": "package-probe", "url": "https://example.invalid/", "headers": {}}) + "\n",
            cwd=temporary, env=environment, capture_output=True, text=True, timeout=30,
        )
        try:
            response = json.loads(probe.stdout)
        except json.JSONDecodeError as error:
            raise RuntimeError("bundled signer failed its isolated Java startup check") from error
        if probe.returncode != 1 or response.get("id") != "package-probe" or response.get("error", {}).get("kind") != "init":
            raise RuntimeError("bundled signer did not report the expected missing-private-assets error")
        shutil.copytree(staged, destination, symlinks=True)
    print(f"Bundled Java modules: {','.join(sorted(modules))}")
