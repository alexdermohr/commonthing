import re
import unittest
from pathlib import Path

import yaml


COMPOSE_DIR = Path(__file__).resolve().parents[3] / "infra" / "compose"


def _services(name: str) -> dict:
    payload = yaml.safe_load((COMPOSE_DIR / name).read_text(encoding="utf-8"))
    return payload["services"]


class ComposeResourceBoundsTests(unittest.TestCase):
    def test_every_production_service_rotates_its_logs(self) -> None:
        base = _services("compose.prod.yml")
        override = _services("compose.vps.override.yml")
        for name in base.keys() | override.keys():
            with self.subTest(service=name):
                service = {**base.get(name, {}), **override.get(name, {})}
                logging = service.get("logging", {})
                self.assertEqual(logging.get("driver"), "json-file")
                self.assertEqual(
                    logging.get("options"), {"max-size": "10m", "max-file": "5"}
                )

    def test_api_and_database_cannot_exhaust_the_host(self) -> None:
        base = _services("compose.prod.yml")
        for name in ("api", "db", "ollama"):
            with self.subTest(service=name):
                self.assertRegex(
                    str(base[name].get("mem_limit")),
                    re.compile(r"^\$\{WELTGEWEBE_\w+_MEMORY_LIMIT:-[1-9]\d*g\}$"),
                )


if __name__ == "__main__":
    unittest.main()
