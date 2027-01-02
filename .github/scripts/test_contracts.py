import unittest
from xml.etree import ElementTree as ET

import check_contracts as contracts


class Contracts(unittest.TestCase):
    def test_android_checks_permissions_actions_and_metadata_with_any_prefix(self):
        for name in contracts.FORBIDDEN:
            attribute = "permission" if ".permission." in name else "name"
            xml = f"""<manifest xmlns:a="http://schemas.android.com/apk/res/android">
              <application>
                <service a:{attribute}="{name}" />
                <service a:permission="android.permission.BIND_QUICK_SETTINGS_TILE"/>
              </application>
            </manifest>"""
            self.assertEqual(contracts.prohibited_declarations(ET.fromstring(xml)), {name})

    def test_target_and_renamed_dependencies(self):
        manifest = {
            "dependencies": {"dirs": "2", "desktop": {"workspace": True}},
            "target": {"cfg(windows)": {"dependencies": {"sys": {"package": "windows-sys"}}}},
            "dev-dependencies": {"tauri": "2"},
        }
        packages = contracts.dependencies(manifest, {"desktop": {"package": "clipd-capture"}})
        self.assertEqual({p for p in packages if contracts.PLATFORM.match(p)},
                         {"windows-sys", "clipd-capture"})

    def test_sdk_names_and_npm_aliases(self):
        names = set(contracts.npm_names({"reporter": "npm:@sentry/react@^9", "lib": "npm:posthog-js"}))
        names.update(["com.google.firebase:firebase-analytics:1", "sentry-tracing"])
        self.assertEqual({n for n in names if contracts.TELEMETRY.match(n)},
                         {"@sentry/react", "posthog-js", "com.google.firebase:firebase-analytics:1",
                          "sentry-tracing"})

    def test_direct_content_logs(self):
        for call in [
            'tracing::debug!(\n  value = ?clip.text,\n  "capture"\n);',
            'warn!("received {clip:?}");',
            'eprintln!("{}", text);',
            'console.log("received", clip.html);',
            'Log.d(TAG, clip.preview)',
            'dbg!(body);',
            'println!("{text}");',
        ]:
            self.assertEqual(list(contracts.log_lines("\n" + call)), [2], call)

    def test_safe_metrics_and_cli_output(self):
        source = """
        // tracing::info!("{text}");
        tracing::debug!(chars = text.len(), html_bytes = html.as_ref().map(String::len), "capture");
        console.log(clip.id);
        println!("{text}");
        """
        self.assertEqual(list(contracts.log_lines(source, cli=True)), [])
