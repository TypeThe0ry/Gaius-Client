#!/usr/bin/env python3
"""Verify the page and integrated server Worker kernel tables in portable HTML."""

import argparse
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import sys


VERSIONS = Path(__file__).resolve().parents[1] / "versions"
MIRROR_SCRIPT = "kernels/kernel-mirror.js"
ROLE_ATTRIBUTES = {"page": "data-gaius-boot-module", "Worker": "data-gaius-worker-script"}
ASSIGNMENT = re.compile(r"\bglobalThis\s*\.\s*__gaiusKernelSemantics\s*=(?!=)")
REQUIRED_ON = {"noise", "light", "worldgen", "shaderxlat"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique_keys(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"duplicate JSON key {key!r}")
        result[key] = value
    return result


def reject_constant(value):
    raise ValueError(f"invalid JSON constant {value}")


JSON = json.JSONDecoder(object_pairs_hook=unique_keys, parse_constant=reject_constant)


def read_json(path):
    try:
        return JSON.decode(path.read_text(encoding="utf-8"))
    except ValueError as error:
        raise ValueError(f"{path}: {error}") from error


def profile_contract(profile_id):
    require(re.fullmatch(r"[\w.-]+", profile_id, re.ASCII), "expected a profile ID from port/versions")
    profile = read_json(VERSIONS / f"{profile_id}.json")
    require(isinstance(profile, dict) and profile.get("id") == profile_id,
            f"profile metadata ID does not match {profile_id!r}")
    approval = profile.get("kernelMirror")
    require(isinstance(approval, dict), "missing kernelMirror approval")
    enabled = approval.get("enabled")
    require(isinstance(enabled, dict) and all(type(value) is bool for value in enabled.values()),
            "kernelMirror.enabled must map kernels to booleans")
    require(all(enabled.get(name) is True for name in REQUIRED_ON),
            f"kernelMirror.enabled must enable {', '.join(sorted(REQUIRED_ON))}")
    require(enabled.get("ore") is False, "kernelMirror.enabled.ore must be false")
    quarantine = approval.get("quarantined", {})
    require(isinstance(quarantine, dict) and all(
        enabled.get(name) is False and isinstance(reason, str) and reason.strip()
        for name, reason in quarantine.items()
    ), "kernelMirror.quarantined must give a nonblank reason for each listed disabled kernel")
    require(enabled.get("mesher") is True or "mesher" in quarantine,
            "mesher must be enabled or explicitly quarantined")
    return enabled


def check_table(table, profile_id, enabled, label):
    require(isinstance(table, dict) and table.keys() == {"schemaVersion", "profile", "kernels"},
            f"{label}: expected exactly schemaVersion, profile and kernels")
    require(type(table["schemaVersion"]) is int and table["schemaVersion"] == 1,
            f"{label}: expected schemaVersion 1")
    require(table["profile"] == profile_id, f"{label}: expected profile {profile_id!r}")
    kernels = table["kernels"]
    require(isinstance(kernels, dict) and kernels.keys() == enabled.keys(),
            f"{label}: kernel inventory differs from profile")
    for name, decision in enabled.items():
        entry = kernels[name]
        require(isinstance(entry, dict) and entry.keys() == {"enabled", "reasons"},
                f"{label}: {name} must contain exactly enabled and reasons")
        require(entry["enabled"] is decision, f"{label}: {name}.enabled must be {str(decision).lower()}")
        reasons = [] if decision else ["PROFILE_DEFAULT_OFF"]
        require(entry["reasons"] == reasons, f"{label}: {name}.reasons must be {reasons}")


def extract_table(source, role):
    assignment = ASSIGNMENT.match(source.lstrip())
    require(assignment is not None, f"{role}: missing kernel table preamble")
    payload = assignment.string[assignment.end():].lstrip()
    try:
        table, end = JSON.raw_decode(payload)
    except ValueError as error:
        raise ValueError(f"{role}: malformed kernel table: {error}") from error
    require(payload[end:].lstrip().startswith(";"), f"{role}: kernel table must end with a semicolon")
    require(not ASSIGNMENT.search(payload, end), f"{role}: extra kernel table assignment")
    return table


class PortableScripts(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=False)
        self.tables = {}
        self.role = None
        self.in_script = False
        self.source = None

    def handle_starttag(self, tag, attrs):
        if tag != "script":
            return
        attributes = dict(attrs)
        roles = [role for role, attr in ROLE_ATTRIBUTES.items() if (attr, MIRROR_SCRIPT) in attrs]
        self.in_script = True
        if not roles:
            return
        require(len(roles) == 1 and len(attributes) == len(attrs), "ambiguous kernel mirror script attributes")
        role = roles[0]
        require(role not in self.tables, f"duplicate {role} kernel mirror script")
        require("src" not in attributes, f"{role}: expected inline kernel mirror script")
        expected_type = None if role == "page" else "text/plain"
        require(attributes.get("type") == expected_type,
                f"{role}: expected {'an executable script' if role == 'page' else 'an inert text/plain script'}")
        self.role = role
        self.source = ""

    def handle_data(self, data):
        if self.role:
            self.source += data
        elif self.in_script:
            require(not ASSIGNMENT.search(data), "kernel table assignment outside page and Worker mirror scripts")

    def handle_endtag(self, tag):
        if tag != "script":
            return
        if self.role:
            self.tables[self.role] = extract_table(self.source, self.role)
            self.role = None
            self.source = None
        self.in_script = False


def check_portable(path, profile_id, enabled, named):
    parser = PortableScripts()
    with path.open(encoding="utf-8") as stream:
        # Portable releases embed large payloads. Stream them without retaining the entire HTML.
        for chunk in iter(lambda: stream.read(1024 * 1024), ""):
            parser.feed(chunk)
    parser.close()
    require(not parser.in_script, "unterminated script")
    for role in ROLE_ATTRIBUTES:
        require(role in parser.tables, f"missing {role} kernel mirror script")
        table = parser.tables[role]
        check_table(table, profile_id, enabled, role)
        if named is not None:
            require(table == named, f"{role}: kernel table differs from named-JAR table")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profile", metavar="PROFILE", help="profile ID from port/versions")
    parser.add_argument("html", metavar="HTML", type=Path, nargs="+", help="portable single-file HTML")
    parser.add_argument("--named-jar-table", type=Path, metavar="JSON",
                        help="compare against output from kernelmirror.mjs table --profile PROFILE")
    args = parser.parse_intermixed_args()

    try:
        enabled = profile_contract(args.profile)
        named = None
        if args.named_jar_table is not None:
            named = read_json(args.named_jar_table)
            check_table(named, args.profile, enabled, str(args.named_jar_table))
    except (OSError, ValueError, RecursionError) as error:
        print(f"FAIL profile={args.profile} {error}", file=sys.stderr)
        return 1

    failed = False
    for path in args.html:
        try:
            check_portable(path, args.profile, enabled, named)
        except (OSError, ValueError, RecursionError) as error:
            print(f"FAIL {path}: {error}", file=sys.stderr)
            failed = True
        else:
            parity = "exact" if named is not None else "skipped"
            print(f"PASS {path} profile={args.profile} tables=2 namedJarParity={parity} profileContract=exact")
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
