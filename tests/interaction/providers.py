"""Run with /usr/bin/python3 tests/interaction/providers.py."""
from pathlib import Path
import json
import runpy
import sys
import tempfile
import unittest

PLUGINS = Path(__file__).resolve().parents[2] / "plugins"
sys.path.insert(0, str(PLUGINS))
from folio_plugin import Reading, Rejected, Session


class Settings:
    def __init__(self):
        self.current = 5
        self.identity = 1
        self.commits = 0

    def read(self, pid):
        return Reading(self.identity, "Settings", "Zoom", [
            dict(name="zoom", label="Zoom", min=1, max=9, step=2, value=self.current)
        ])

    def preview(self, reading, values):
        return "Update zoom"

    def commit(self, reading, values):
        self.current = values["zoom"]
        self.commits += 1


class Protocol(unittest.TestCase):
    def setUp(self):
        self.provider = Settings()
        self.session = Session(self.provider)
        self.rev = self.session.handle(dict(op="inspect", pid=999))["revision"]

    def prepare(self, **values):
        return self.session.handle(dict(op="prepare", revision=self.rev, values=values))

    def apply(self, token):
        self.session.handle(dict(op="apply", revision=self.rev, token=token))

    def test_invalid_requests_never_commit(self):
        self.assertRaises(Rejected, self.session.handle, dict(op="inspect", pid=1000))
        for values in ({}, dict(zoom=3, extra=3), dict(zoom=True), dict(zoom=2),
                       dict(zoom=11), dict(zoom=5), dict(zoom="3")):
            self.assertRaises(Rejected, self.prepare, **values)
        self.assertRaises(Rejected, self.apply, "unreviewed")
        self.assertEqual(self.provider.commits, 0)

    def test_review_is_single_use_and_expires_with_state(self):
        token = self.prepare(zoom=3)["token"]
        self.provider.identity += 1
        self.assertRaises(Rejected, self.apply, token)
        self.provider.identity -= 1
        self.assertRaises(Rejected, self.apply, token)
        new = self.prepare(zoom=9)["token"]
        self.apply(new)
        self.assertRaises(Rejected, self.apply, new)
        self.assertEqual(self.provider.commits, 1)

    def test_new_read_or_review_revokes_old_token(self):
        old = self.prepare(zoom=3)["token"]
        self.prepare(zoom=7)
        self.assertRaises(Rejected, self.apply, old)
        token = self.prepare(zoom=3)["token"]
        self.session.handle(dict(op="inspect", pid=999))
        self.assertRaises(Rejected, self.apply, token)
        self.assertEqual(self.provider.commits, 0)


class LiveProtocol(unittest.TestCase):
    def setUp(self):
        self.app = Settings()
        self.session = Session(self.app, live=True)

    def test_scoped_one_shot_and_latest_read(self):
        self.assertIsNone(self.session.invalidate())
        plain = Session(self.app)
        self.assertNotIn("live", plain.handle(dict(op="inspect", pid=999)))
        self.assertIsNone(plain.invalidate())
        first = self.session.handle(dict(op="inspect", pid=999))
        self.assertTrue(first["live"])
        refresh = dict(op="refresh", revision=first["revision"])
        self.assertRaises(Rejected, self.session.handle, refresh)
        self.app.current = 3
        self.assertEqual(json.loads(self.session.invalidate()),
                         dict(id=0, version=1, body=dict(op="changed", revision=first["revision"])))
        self.app.current = 7
        self.assertIsNone(self.session.invalidate())
        self.assertRaises(Rejected, self.session.handle, dict(op="refresh", revision="wrong"))
        latest = self.session.handle(refresh)
        self.assertEqual(latest["controls"][0]["value"], 7)
        self.assertNotEqual(first["revision"], latest["revision"])
        self.assertRaises(Rejected, self.session.handle, refresh)
        self.app.identity += 1
        self.assertIsNotNone(self.session.invalidate())
        self.assertRaises(Rejected, self.session.handle, dict(op="refresh", revision=latest["revision"]))

    def test_reverted_change_still_revokes_token(self):
        rev = self.session.handle(dict(op="inspect", pid=999))["revision"]
        prepared = self.session.handle(dict(op="prepare", revision=rev, values=dict(zoom=9)))
        self.app.current = 3
        self.session.invalidate()
        self.app.current = 5
        self.assertIsNone(self.session.prepared)
        self.assertRaises(Rejected, self.session.handle,
                          dict(op="apply", revision=rev, token=prepared["token"]))
        self.assertEqual(self.app.commits, 0)


class Proofs:
    def __init__(self):
        self.received = []
        self.items = [dict(id="a", label="Front"), dict(id="b", label="Back")]

    def read(self, pid):
        return Reading("fixed", "Studio", "Layout",
                       properties=[
                           dict(type="text", name="job", label="Job", max_length=10, value="Demo"),
                           dict(type="boolean", name="color", label="Colour", value=False),
                           dict(type="choice", name="size", label="Size", value="a4",
                                options=[dict(id="a4", label="A4"), dict(id="a5", label="A5")])],
                       collections=[dict(name="sides", label="Sides", items=self.items,
                                         selection=dict(mode="multiple", selected=["a"]))],
                       actions=[dict(name="proof", label="Preview", inputs=["sides", "color"])])

    def preview_action(self, reading, action, arguments):
        return "Add a proof"

    def commit_action(self, reading, action, arguments):
        self.received.append((action, arguments))


class TypedProtocol(unittest.TestCase):
    def setUp(self):
        self.provider = Proofs()
        self.session = Session(self.provider)
        self.rev = self.session.handle(dict(op="inspect", pid=2))["revision"]
        self.arguments = dict(sides=["b"], color=True)

    def prepare(self, args, name="proof"):
        return self.session.handle(dict(op="prepare_action", revision=self.rev,
                                        action=name, arguments=args))["token"]

    def apply(self, token, name="proof"):
        return self.session.handle(dict(op="apply_action", revision=self.rev,
                                        action=name, token=token))

    def test_review_binds_operation_inputs_and_token(self):
        token = self.prepare(self.arguments)
        self.assertRaises(Rejected, self.apply, token, "different")
        self.assertRaises(Rejected, self.apply, token)
        token = self.prepare(self.arguments)
        self.assertRaises(Rejected, self.session.handle, dict(op="apply", revision=self.rev, token=token))
        token = self.prepare(self.arguments)
        self.arguments["sides"].clear()
        result = self.apply(token)
        self.assertEqual(result["op"], "executed")
        self.assertEqual(result["token"], token)
        self.assertNotEqual(result["snapshot"]["revision"], self.rev)
        self.assertRaises(Rejected, self.apply, token)
        self.assertEqual(self.provider.received, [("proof", {"sides": ["b"], "color": True})])

    def test_mutable_rows_and_invalid_arguments(self):
        for args in [dict(sides=["a"], color=1), dict(sides=["b", "a"], color=True),
                     dict(sides=["missing"], color=False), dict(sides=["a", "a"], color=False),
                     dict(sides=[], color=True, extra=3), dict(color=True)]:
            self.assertRaises(Rejected, self.prepare, args)
        self.assertRaises(Rejected, self.prepare, self.arguments, "other")
        token = self.prepare(self.arguments)
        self.provider.items[1]["label"] = "Replaced"
        self.assertRaises(Rejected, self.apply, token)
        self.assertEqual(self.provider.received, [])

    def test_property_constraints_are_checked_before_preview(self):
        reading = self.session.current
        for key, value in [("color", 1), ("job", "way too long"), ("size", "A5"),
                           ("job", "hidden\\nline"), ("sides", ["x"])]:
            values = dict(reading.values())
            values[key] = value
            self.assertRaises(Rejected, reading.validate, values)


class Calc(unittest.TestCase):
    def test_existing_file_needs_manual_save(self):
        office = runpy.run_path(str(PLUGINS / "folio-calc"))["office"]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "existing.ods"
            with office(True, None) as calc:
                calc.doc.storeAsURL(path.as_uri(), ())
            original = path.read_bytes()
            with office(True, path) as calc:
                calc.controller.select(calc.doc.Sheets.getByIndex(0).getCellRangeByName("B2"))
                session = Session(calc)
                revision = session.handle(dict(op="inspect", pid=1))["revision"]
                review = session.handle(dict(op="prepare", revision=revision, values=dict(b2=410)))
                session.handle(dict(op="apply", revision=revision, token=review["token"]))
                self.assertEqual(calc.controller.Selection.Value, 410)
                self.assertTrue(calc.doc.isModified())
            self.assertEqual(original, path.read_bytes())

    def test_live_sheet(self):
        office = runpy.run_path(str(PLUGINS / "folio-calc"))["office"]
        with office(True, None) as calc:
            session = Session(calc)
            sheet = calc.doc.Sheets.getByIndex(0)
            cells = sheet.getCellRangeByName
            def select(address):
                calc.controller.select(cells(address))

            def inspect():
                return session.handle(dict(op="inspect", pid=1))

            def prepare(**values):
                rev = inspect()["revision"]
                proposal = session.handle(dict(op="prepare", revision=rev, values=values))
                return dict(op="apply", revision=rev, token=proposal["token"])

            self.assertEqual(inspect()["metrics"][0]["expression"], "b2 * b3")
            change = prepare(b2=400, b3=65)
            select("B3")
            self.assertRaises(Rejected, session.handle, change)
            self.assertEqual(cells("B2").Value, 380)
            select("B2:B3")
            change = prepare(b2=400, b3=65)
            cells("B3").Value = 60
            self.assertRaises(Rejected, session.handle, change)
            self.assertEqual(cells("B3").Value, 60)
            session.handle(prepare(b2=400, b3=65))
            self.assertEqual(cells("B4").Value, 26000)
            self.assertEqual(cells("B4").Formula, "=B2*B3")
            select("B2")
            session.handle(prepare(b2=300))
            self.assertEqual(cells("B4").Value, 19500)
            for region in ("B4", "A2:B2", "B3:B4", "D1"):
                select(region)
                self.assertEqual(inspect()["controls"], [])
            select("A1:D3")
            self.assertRaises(Rejected, inspect)
            select("B3")
            cells("B3").Value = 3.5
            self.assertEqual(inspect()["controls"], [])
            cells("B3").Value = 55
            date = cells("B3")
            original = date.NumberFormat
            import uno
            date.NumberFormat = calc.doc.getNumberFormats().getStandardFormat(
                uno.getConstantByName("com.sun.star.util.NumberFormat.DATE"),
                uno.createUnoStruct("com.sun.star.lang.Locale"))
            self.assertEqual(inspect()["controls"], [])
            date.NumberFormat = original
            sheet.protect("test")
            self.assertEqual(inspect()["controls"], [])
            self.assertFalse(calc.doc.hasLocation())


if __name__ == "__main__":
    unittest.main()
