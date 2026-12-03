"""Exercise the shell download policies without external network or a game build."""

import hashlib
import http.server
import json
import os
import shutil
import ssl
import subprocess
import tarfile
import tempfile
import threading
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = ROOT / "port/scripts"


def section(path, start, end):
    text = path.read_text().split(start, 1)[1]
    return start + text.split(end, 1)[0]


class DownloadPolicyTest(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.work = Path(work.name)
        self.bin = self.work / "bin"
        self.bin.mkdir()
        self.env = {"PATH": f"{self.bin}{os.pathsep}{os.defpath}", "LC_ALL": "C"}

    def shell(self, *args, **env):
        return subprocess.run(["bash", *args], cwd=self.work, env=self.env | env,
                              capture_output=True, text=True, timeout=15)

    def stub(self, path, body):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("#!/usr/bin/env bash\nset -eu\n" + body + "\n")
        path.chmod(0o755)

    def test_mappings_redirect_and_digest(self):
        body = b"synthetic mappings\n"
        served = []
        mode = "good"

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                served.append(self.headers["Host"])
                if mode == "redirect" and len(served) == 1:
                    self.send_response(302)
                    self.send_header("Location", "https://redirect.invalid/next")
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                else:
                    response = b"wrong bytes" if mode == "bad-hash" else body
                    self.send_response(200)
                    self.send_header("Content-Length", str(len(response)))
                    self.end_headers()
                    self.wfile.write(response)

            def log_message(self, *args):
                pass

        cert = self.work / "tls.pem"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                        "-subj", "/CN=loopback", "-keyout", str(cert), "-out", str(cert)],
                       check=True, capture_output=True, timeout=15)
        server = http.server.HTTPServer(("127.0.0.1", 0), Handler)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert)
        server.socket = context.wrap_socket(server.socket, server_side=True)
        self.addCleanup(server.server_close)
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        self.addCleanup(worker.join)
        self.addCleanup(server.shutdown)
        version = self.work / "port/versions/1.21.11.json"
        version.parent.mkdir(parents=True)
        version.write_text(json.dumps({"official": {"clientMappingsSha1": hashlib.sha1(body).hexdigest()}}))
        download = section(ROOT / "patcher/selfbuild.sh", "        # Mojang does not install", "\n    fi")
        shell = '''set -euo pipefail
source "$1"
root=$PWD version=1.21.11 output=$PWD/$2
mkdir "$output"
curl() {
    # Redirect every test connection to loopback, including a forbidden second hop.
    command curl --disable --noproxy '*' --connect-to "::127.0.0.1:$TEST_PORT" --insecure "$@"
}
'''
        for mode, expected in [("good", 0), ("redirect", 47), ("bad-hash", 1)]:
            with self.subTest(mode=mode):
                served.clear()
                result = self.shell("-c", shell + download,
                                    "test", str(SCRIPTS / "version-profile.sh"), mode,
                                    TEST_PORT=str(server.server_port))
                self.assertEqual(result.returncode, expected, result.stderr)
                self.assertEqual(len(served), 1, served)
                output = self.work / mode / "mappings.txt"
                if expected == 0:
                    self.assertEqual(output.read_bytes(), body)
                else:
                    self.assertFalse(output.exists())

    def test_mojang_helper_refuses_non_allowlisted_initial_host(self):
        result = self.shell("-c", '''source "$1"
curl() { echo 'unexpected curl'; return 99; }
gaius_mojang_curl https://redirect.invalid/client.txt
''', "test", str(SCRIPTS / "version-profile.sh"))
        self.assertEqual(result.returncode, 1)
        self.assertIn("Refusing a non-official Minecraft download URL", result.stderr)
        self.assertEqual(result.stdout, "")

    def test_maven_client_fixture_and_wrapper_policy(self):
        scripts = self.work / "port/scripts"
        scripts.mkdir(parents=True)
        for name in ("version-profile.sh", "jsbody-minifier-fixture.sh"):
            shutil.copy(SCRIPTS / name, scripts / name)
        self.stub(scripts / "run-python.sh", "exit 0")
        self.stub(self.bin / "node", "exit 0")
        wrapper = self.work / "port/mvnw"
        self.stub(wrapper, 'printf "%s %s\\n" "${GAIUS_MAVEN_OFFLINE:-unset}" "$*"')
        script = SCRIPTS / "build-teavm.sh"
        preflight = section(script, 'if [[ "${GAIUS_SKIP_JSBODY_FIXTURE', '\nversion=')
        policy = section(script, '# Provision the locked repository', '\nnode ')
        setup = section(script, 'maven_repository="', 'if [[ "${GAIUS_SKIP_JSBODY_FIXTURE')
        compile_client = section(script, 'gaius_apply_teavm_heap ', '\nbuild_status=')
        shell = '''set -euo pipefail
root=$PWD
source port/scripts/version-profile.sh
build_root=$PWD/out
mkdir -p "$build_root"
pom=client.xml log=$build_root/maven.log
'''
        matrix = [({}, True), ({"GAIUS_MAVEN_ONLINE": "false"}, True),
                  ({"GAIUS_MAVEN_ONLINE": "true"}, False),
                  ({"GAIUS_MAVEN_ONLINE": "true", "GAIUS_MAVEN_OFFLINE": "true"}, True),
                  ({"GAIUS_MAVEN_ONLINE": "true", "GAIUS_BUILD_OFFLINE": "true"}, True)]
        for options, offline in matrix:
            with self.subTest(**options):
                result = self.shell("-c", shell + policy + "\n" + setup + preflight + "\n" + compile_client + '\ncat "$log"',
                                    GAIUS_BUILD_ROOT=str(self.work / "out"),
                                    GAIUS_MAVEN_REPOSITORY=str(self.work / "repo"), **options)
                if not offline:
                    self.assertEqual(result.returncode, 2, result.stderr)
                    self.assertIn("offline-only", result.stderr)
                    self.assertEqual(result.stdout, "")
                    continue
                self.assertEqual(result.returncode, 0, result.stderr)
                calls = result.stdout.splitlines()
                self.assertEqual(len(calls), 2)
                self.assertIn("fixtures/jsbody-minifier/pom.xml", calls[0])
                self.assertIn("--file client.xml", calls[1])
                for call in calls:
                    self.assertEqual(call.startswith("true "), offline, call)
                    self.assertEqual("--offline" in call.split(), offline, call)

        # Exercise the real wrapper with an empty tool cache. A fake curl
        # records whether Maven bootstrap would access the network.
        profile = self.work / "port/versions"
        profile.mkdir()
        shutil.copy(ROOT / "port/versions/1.21.11.json", profile)
        lock = self.work / "patcher/toolchain.lock"
        lock.parent.mkdir()
        shutil.copy(ROOT / "patcher/toolchain.lock", lock)
        maven_version = json.loads(lock.read_text())["maven"]["version"]
        (self.work / "port/config.json").write_text(json.dumps({
            "mavenVersion": maven_version, "versionProfile": "versions/1.21.11.json",
        }))
        shutil.copy(ROOT / "port/mvnw", wrapper)
        self.stub(self.bin / "java", "exit 0")
        self.stub(self.bin / "javac", "echo 'javac 25.0.0'")
        self.stub(self.bin / "curl", "echo 'Maven bootstrap requested'; exit 42")
        invoke = shell + policy + "\n" + setup + 'port/mvnw --version\n'
        for options, status in [({}, 1), ({"GAIUS_MAVEN_ONLINE": "true"}, 2),
                                ({"GAIUS_MAVEN_ONLINE": "true", "GAIUS_BUILD_OFFLINE": "true"}, 1)]:
            with self.subTest(bootstrap=options):
                result = self.shell("-c", invoke, GAIUS_JAVA_HOME=str(self.work),
                                    GAIUS_MAVEN_REPOSITORY=str(self.work / "repo"), **options)
                self.assertEqual(result.returncode, status, result.stderr)
                if status == 1:
                    self.assertIn("Missing offline Maven toolchain", result.stderr)
                    self.assertEqual(result.stdout, "")
                else:
                    self.assertIn("offline-only", result.stderr)
                    self.assertEqual(result.stdout, "")

    def test_shader_fetch_needs_separate_opt_in(self):
        pins = ROOT / "port/wasm/shader-toolchain/pins.env"
        pin = json.loads((ROOT / "patcher/toolchain.lock").read_text())["wasm"]["shader"]["sourceArchives"]["SHADERC"]
        self.stub(self.bin / "emcc", 'source "$PINS"\nprintf "%s (%s)\\n" "$GAIUS_ST_EMSCRIPTEN_VERSION" "$GAIUS_ST_EMSCRIPTEN_COMMIT"')
        for name in ("em++", "emcmake", "cmake", "ninja"):
            self.stub(self.bin / name, "exit 99")
        self.stub(self.bin / "git", 'echo "unexpected git" >&2; exit 99')
        self.stub(self.bin / "curl", 'printf "FETCH %s\\n" "${!#}"; exit 42')
        matrix = [({}, False), ({"GAIUS_MAVEN_ONLINE": "true"}, False),
                  ({"GAIUS_SHADER_SOURCE_ONLINE": "true"}, True),
                  ({"GAIUS_SHADER_SOURCE_ONLINE": "true", "GAIUS_BUILD_OFFLINE": "true"}, False)]
        for options, fetch in matrix:
            with self.subTest(**options):
                result = self.shell(str(SCRIPTS / "build-wasm-shader-toolchain.sh"), "--work", "shader",
                                    PINS=str(pins), **options)
                if fetch:
                    self.assertEqual(result.returncode, 42, result.stderr)
                    self.assertIn("FETCH " + pin["url"], result.stdout)
                else:
                    self.assertEqual(result.returncode, 1, result.stderr)
                    self.assertIn("missing offline source", result.stderr)
                    self.assertNotIn("FETCH ", result.stdout)

    def test_fetch_version_limits_hosts_with_shared_no_redirect_policy(self):
        fetch = section(SCRIPTS / "fetch-version.sh", "curl_with_retries() {", "\n\nversion_entry=")
        script = 'source "$1"\ncurl() { printf "%s\\n" "$@"; }\n' + fetch + '\ncurl_with_retries "$2"'
        for host in ("piston-meta.mojang.com", "piston-data.mojang.com", "libraries.minecraft.net",
                     "resources.download.minecraft.net", "launchermeta.mojang.com"):
            with self.subTest(host=host):
                url = f"https://{host}/fixture"
                result = self.shell("-c", script, "test", str(SCRIPTS / "version-profile.sh"), url)
                if host == "launchermeta.mojang.com":
                    self.assertEqual(result.returncode, 1, result.stderr)
                    self.assertEqual(result.stdout, "")
                else:
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertIn("--max-redirs\n0\n", result.stdout)
                    self.assertTrue(result.stdout.endswith(url + "\n"))

    def test_shader_cold_provision_preserves_opt_in_and_offline_precedence(self):
        recipe = self.work / "patcher/recipes/provision-shader-263.sh"
        recipe.parent.mkdir(parents=True)
        shutil.copy2(ROOT / recipe.relative_to(self.work), recipe)
        lock = self.work / "patcher/toolchain.lock"
        pins = json.loads((ROOT / lock.relative_to(self.work)).read_bytes())
        shader = pins["wasm"]["shader"]
        pins_file = self.work / "port/wasm/shader-toolchain/pins.env"
        pins_file.parent.mkdir(parents=True)
        shutil.copy2(ROOT / pins_file.relative_to(self.work), pins_file)
        sdk_root = self.work / "sdk-fixture"
        self.stub(sdk_root / "emscripten/emcc", "exit 99")
        self.stub(sdk_root / "bin/clang", "exit 99")
        (sdk_root / "emscripten/emscripten-version.txt").write_text(shader["sdk"]["emscripten"] + "-git")
        sdk = self.work / "sdk.tar.xz"
        with tarfile.open(sdk, "w:xz") as archive:
            archive.add(sdk_root, arcname="fixture-sdk")
        loader = self.work / "loader.zip"
        loader.write_bytes(b"fixture loader")
        for path, pin in ((sdk, next(p for p in shader["sdk"]["downloads"] if p["platform"] == "linux-x64")),
                          (loader, shader["prebuiltArchive"])):
            body = path.read_bytes()
            pin.update(bytes=len(body), sha256=hashlib.sha256(body).hexdigest())
        lock.write_text(json.dumps(pins))
        self.stub(self.bin / "curl", '''while [[ "$1" != --output ]]; do shift; done
cp "$FIXTURE/$2" "$2"''')
        tools = self.work / "tools"
        self.stub(tools / "node/bin/node", "exit 99")
        self.stub(self.work / "port/scripts/build-wasm-shader-toolchain.sh", '''
while [[ "$1" != --work ]]; do shift; done
[[ ! -e "$2" && -z ${FIXTURE:-} ]]
printf 'cold child: source-online=%s build-offline=%s\n' "${GAIUS_SHADER_SOURCE_ONLINE:-unset}" "${GAIUS_BUILD_OFFLINE:-unset}"
[[ ${GAIUS_SHADER_SOURCE_ONLINE:-false} == true && ${GAIUS_BUILD_OFFLINE:-false} != true ]]''')
        for offline, status in [("false", 0), ("true", 1)]:
            with self.subTest(offline=offline):
                result = self.shell(str(recipe), str(tools), GAIUS_SHADER_SOURCE_ONLINE="true",
                                    GAIUS_BUILD_OFFLINE=offline, FIXTURE=str(self.work))
                self.assertEqual(result.returncode, status, result.stdout + result.stderr)
                self.assertIn(f"cold child: source-online=true build-offline={offline}", result.stdout)

    def test_shader_archive_rejects_wrong_hash_before_extraction(self):
        pins = ROOT / "port/wasm/shader-toolchain/pins.env"
        self.stub(self.bin / "emcc", 'source "$PINS"\nprintf "%s (%s)\\n" "$GAIUS_ST_EMSCRIPTEN_VERSION" "$GAIUS_ST_EMSCRIPTEN_COMMIT"')
        for name in ("em++", "emcmake", "cmake", "ninja", "tar", "git"):
            self.stub(self.bin / name, "exit 99")
        locked = json.loads((ROOT / "patcher/toolchain.lock").read_bytes())["wasm"]["shader"]["sourceArchives"]["SHADERC"]
        self.stub(self.bin / "curl", '''[[ " $* " == *' --max-redirs 0 '* ]]
while [[ "$1" != --output ]]; do shift; done
[[ ${!#} == "$URL" ]]
truncate -s "$BYTES" "$2"''')
        result = self.shell(str(SCRIPTS / "build-wasm-shader-toolchain.sh"), "--work", "shader",
                            GAIUS_SHADER_SOURCE_ONLINE="true", PINS=str(pins),
                            URL=locked["url"], BYTES=str(locked["bytes"]))
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("Shader source size or SHA-256 mismatch: SHADERC", result.stderr)
        self.assertFalse((self.work / "shader/src/shaderc").exists())
        self.assertEqual(list((self.work / "shader/source-archives").iterdir()), [])
