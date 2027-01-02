"""Check shipping declarations and flag direct clip logging. Python 3.11+.

These checks cover known SDKs and common direct logging forms. They cannot
detect arbitrary network traffic, data flow through aliases or dynamic calls.
"""
import json
from pathlib import Path
import re
import tomllib
from xml.etree import ElementTree as ET

ROOT = Path(__file__).resolve().parents[2]
DESKTOP = ROOT / "apps/desktop"
TAURI = DESKTOP / "src-tauri"
ANDROID = TAURI / "gen/android/app"
ENDPOINT = "https://github.com/abhijitdalal26/cliptrail/releases/latest/download/latest.json"

ANDROID_NS = "{http://schemas.android.com/apk/res/android}"
FORBIDDEN = {
    "android.permission.BIND_ACCESSIBILITY_SERVICE",
    "android.accessibilityservice.AccessibilityService",
    "android.accessibilityservice",
    "android.permission.BIND_INPUT_METHOD",
    "android.view.InputMethod",
    "android.view.im",
}


def prohibited_declarations(manifest):
    return {
        value for node in manifest.iter()
        for attr, value in node.attrib.items()
        if attr in (ANDROID_NS + "name", ANDROID_NS + "permission") and value in FORBIDDEN
    }


def dependencies(manifest, workspace):
    for section in (manifest, *manifest.get("target", {}).values()):
        for alias, spec in section.get("dependencies", {}).items():
            if isinstance(spec, dict) and spec.get("workspace"):
                spec = workspace[alias]
            yield spec.get("package", alias) if isinstance(spec, dict) else alias


# Direct runtime edges only. Transitive OS bindings are common even for portable crates.
PLATFORM = re.compile(
    r"^(?:clipd-|tauri(?:-|$)|windows(?:-|$)|objc2?(?:-|$)|wayland-|x11|"
    r"arboard$|clipboard(?:-|$)|jni$|android-|cocoa$|core-graphics$|winapi$)"
)
TELEMETRY = re.compile(
    r"^(?:@(?:sentry|segment|amplitude|opentelemetry|datadog|mixpanel|posthog)/|"
    r"(?:sentry|posthog|opentelemetry|mixpanel|amplitude|tracing-opentelemetry)(?:-|$)|"
    r"io\.sentry:|com\.(?:amplitude|mixpanel|segment|posthog|datadog)\.|"
    r"com\.google\.firebase:firebase-(?:analytics|crashlytics)|@firebase/analytics|"
    r"@vercel/analytics|react-ga4?$|analytics-node$)"
)


def npm_names(packages):
    for name, version in packages.items():
        yield name
        if alias := re.match(r"npm:((?:@[^/]+/)?[^@]+)", version):
            yield alias[1]


# Keep diagnostics free of the actual source lines. Do not flag length metrics,
# literal descriptions of clip fields, or intentional CLI stdout.
LOG = re.compile(
    r"(?m)^[ \t]*(?:(?:(?:tracing|log)::)?(?:trace|debug|info|warn|error)!|"
    r"(?P<stdout>println!)|eprintln!|dbg!|console\.(?:log|debug|info|warn|error)|Log\.[vdiwe])\s*\("
    r"(?P<args>[^;]*?)\);?[ \t]*$"
)
BODY = re.compile(
    r"\{(?:clip|text|html|body|preview)(?:[:}])|\$\{?\w+\.(?:text|html|preview|body)\}|"
    r"(?:^|[,=(?%&]|\$)\s*[?%&]?(?:clip|text|body|html|preview|\w+\.(?:text|html|preview|body))"
    r"(?=\s*(?:,|$|\}|\.(?:as_deref|as_ref|unwrap|clone|to_string)\(\)(?!\.)))"
)


def log_lines(source, *, cli=False):
    for call in LOG.finditer(source):
        if not (cli and call["stdout"]) and BODY.search(call["args"]):
            yield source.count("\n", 0, call.start()) + 1


def violations():
    main = ANDROID / "src/main/AndroidManifest.xml"
    for path in {main, *(ANDROID / "src").glob("*/AndroidManifest.xml")}:
        for value in prohibited_declarations(ET.parse(path)):
            yield f"{path.relative_to(ROOT)}: prohibited Android capture declaration {value}"

    config = json.loads((TAURI / "tauri.conf.json").read_text("utf8"))
    if config["plugins"]["updater"]["endpoints"] != [ENDPOINT]:
        yield "Updater must use only the fixed ClipTrail GitHub latest.json endpoint"

    cargo = tomllib.loads((ROOT / "Cargo.toml").read_text("utf8"))["workspace"]
    packages = set()
    for member in cargo["members"]:
        for path in ROOT.glob(f"{member}/Cargo.toml"):
            manifest = tomllib.loads(path.read_text("utf8"))
            for name in dependencies(manifest, cargo["dependencies"]):
                if manifest["package"]["name"] == "clipd-core" and PLATFORM.match(name):
                    yield f"clipd-core: keep platform and application dependency {name} outside core"
                packages.add(name)
    npm = json.loads((DESKTOP / "package.json").read_text("utf8"))
    for key in ("dependencies", "optionalDependencies"):
        packages.update(npm_names(npm.get(key, {})))
    gradle = (ANDROID / "build.gradle.kts").read_text("utf8")
    packages.update(re.findall(r'(?m)^\s*(?:implementation|api|runtimeOnly)\s*\(\s*"([^"]+)"', gradle))
    for name in sorted(packages):
        if TELEMETRY.match(name):
            yield f"Remove telemetry SDK {name}"

    for folder in [*ROOT.glob("crates/*/src"), TAURI / "src", DESKTOP / "src", ANDROID / "src/main/java"]:
        for path in folder.rglob("*"):
            if path.suffix in {".rs", ".kt", ".ts", ".tsx"}:
                for line in log_lines(path.read_text("utf8"), cli=folder.parent.name == "clipd-cli"):
                    yield f"{path.relative_to(ROOT)}:{line}: keep clipboard content out of logs"


if __name__ == "__main__":
    errors = list(violations())
    for error in errors:
        print(error)
    raise SystemExit(bool(errors))
