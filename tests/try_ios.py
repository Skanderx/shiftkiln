"""Offline coverage for Shiftkiln's embedded simulator command."""
import json
import os
from pathlib import Path
import plistlib
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

helper = runpy.run_path(str(Path(__file__).resolve().parents[1] / "scripts" / "try-ios"))
udid = "AAAAAAAA-0000-0000-0000-000000000001"
device = {"isAvailable": True, "name": "iPhone 17", "udid": udid}
runtime = "com.apple.CoreSimulator.SimRuntime.iOS-27-2"


class SimulatorTests(unittest.TestCase):
    def test_never_picks_an_ambiguous_name_or_non_ios_device(self):
        select = helper["select_device"]
        other = dict(device, udid=udid[:-1] + "2")
        with self.assertRaises(ValueError):
            select({runtime: [device, other]}, "iPhone 17")
        self.assertEqual(select({runtime: [device, other]}, udid), udid)
        with self.assertRaises(ValueError):
            select({runtime: [dict(device, isAvailable=False)], "watchOS": [device]}, udid)

    def test_rejects_products_outside_the_task_build_directory(self):
        app = {"buildSettings": {
            "PRODUCT_TYPE": "com.apple.product-type.application",
            "PLATFORM_NAME": "iphonesimulator",
            "TARGET_BUILD_DIR": "/unexpected",
            "FULL_PRODUCT_NAME": "Demo.app",
        }}
        with self.assertRaises(ValueError):
            helper["app_path"]([app], Path("/derived"))

    def test_install_and_display_the_same_device_after_a_successful_build(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            hub = root / "Applications" / "DeviceHub.app"
            hub.mkdir(parents=True)
            build = root / "DerivedData" / "Products"
            app = build / "A test.app"
            app.mkdir(parents=True)
            (app / "Info.plist").write_bytes(plistlib.dumps({"CFBundleIdentifier": "test.fake.app"}))
            settings = [{"buildSettings": {
                "PRODUCT_TYPE": "com.apple.product-type.application",
                "PLATFORM_NAME": "iphonesimulator",
                "TARGET_BUILD_DIR": str(build),
                "FULL_PRODUCT_NAME": app.name,
            }}]
            data = [json.dumps({"devices": {runtime: [device]}}), json.dumps(settings)]
            env = {"SHIFTKILN_TRY_DIR": str(root), "DEVELOPER_DIR": str(root / "Developer")}
            with patch.dict(os.environ, env, clear=True), \
                    patch.object(sys, "argv", ["try-ios", "A test", "iPhone 17"]), \
                    patch.object(subprocess, "check_output", side_effect=data), \
                    patch.object(subprocess, "run") as run:
                helper["main"]()
            calls = [call.args[0] for call in run.call_args_list]
            self.assertEqual(len(calls), 5)
            self.assertIn(f"platform=iOS Simulator,id={udid}", calls[0])
            self.assertIn("A test", calls[0])
            self.assertEqual(calls[1][2:], ("bootstatus", udid, "-b"))
            self.assertEqual(calls[2][2:], ("install", udid, app))
            self.assertEqual(calls[3][2:], ("launch", "--terminate-running-process", udid, "test.fake.app"))
            self.assertEqual(calls[4][-1], f"devices://device/open?id={udid}")


if __name__ == "__main__":
    unittest.main()
