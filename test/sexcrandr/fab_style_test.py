"""Studio material selection and cache inputs. Needs the renderer Python packages, no KiCad."""

import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "deploy/sexcrandr"))

from kicad_mcp import sexpr
from kicad_mcp.sexcrandr import prepare, textures


class FabStyleTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.pcb = Path(tmp.name) / "example.rev2.kicad_pcb"
        self.pcb.write_text(
            '(kicad_pcb (setup (stackup (layer "F.Mask" (color "Blue")) (copper_finish "OSP"))))'
        )
        self.fab = self.pcb.with_suffix(".fab.json")

    def spec(self, **fields):
        data = dict(kind="pcb", source=self.pcb.name, options={"color": "black", "finish": "enig"})
        self.fab.write_text(json.dumps({**data, **fields}))

    def style(self, **overrides):
        return textures.detect_board_style(
            sexpr.parse(self.pcb.read_text()), fab=prepare.fab_style(self.pcb), overrides=overrides
        )

    def test_each_field_has_its_own_precedence(self):
        self.assertEqual(self.style(), dict(soldermask="blue", finish="osp", silkscreen="white"))
        self.spec()
        self.assertEqual(self.style(), dict(soldermask="black", finish="enig", silkscreen="white"))
        self.assertEqual(self.style(soldermask="white"), dict(soldermask="white", finish="enig", silkscreen="black"))
        self.assertEqual(self.style(finish="hasl"), dict(soldermask="black", finish="hasl", silkscreen="white"))
        self.spec(options={"color": "yellow", "finish": []})
        self.assertEqual(self.style(), dict(soldermask="yellow", finish="osp", silkscreen="black"))
        self.spec(options={"color": "unknown", "finish": "hasl_lead_free"})
        self.assertEqual(self.style(), dict(soldermask="blue", finish="hasl", silkscreen="white"))
        self.pcb.write_text("(kicad_pcb)")
        self.fab.unlink()
        self.assertEqual(self.style(), dict(soldermask="green", finish="enig", silkscreen="white"))

    def test_only_the_matching_board_spec_is_used(self):
        for source in ("other.kicad_pcb", "../" + self.pcb.name, str(self.pcb), None):
            self.spec(source=source)
            self.assertEqual(prepare.fab_style(self.pcb), {})
        self.spec(kind="3dp")
        self.assertEqual(prepare.fab_style(self.pcb), {})
        for invalid in ("{", "null", "[]"):
            self.fab.write_text(invalid)
            self.assertEqual(prepare.fab_style(self.pcb), {})
        self.spec(source="./" + self.pcb.name)
        self.assertEqual(prepare.fab_style(self.pcb)["soldermask"], "black")
        other = self.fab.rename(self.fab.with_name("other.fab.json"))
        self.assertEqual(prepare.fab_style(self.pcb), {})
        if os.name != "nt":
            self.fab.symlink_to(other)
            self.assertEqual(prepare.fab_style(self.pcb), {})

    def test_cache_tracks_creation_changes_and_removal(self):
        def digest():
            return prepare._compute_digest(self.pcb, {}, 4096, False)

        self.assertIn(self.fab, prepare.source_fingerprint(self.pcb)[1])
        initial = digest()
        self.spec()
        black = digest()
        self.assertNotEqual(initial, black)
        self.spec(qty=10)
        self.assertEqual(digest(), black)
        self.spec(options={"color": "black", "finish": "osp"})
        self.assertNotEqual(digest(), black)
        self.spec(options={"color": "red", "finish": "enig"})
        self.assertNotEqual(digest(), black)
        self.fab.unlink()
        self.assertEqual(digest(), initial)


if __name__ == "__main__":
    unittest.main()
