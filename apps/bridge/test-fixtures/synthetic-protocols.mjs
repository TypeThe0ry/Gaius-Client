import {mkdirSync, writeFileSync} from "node:fs";
import {join} from "node:path";
import {LOGIN_LAYOUT_VERSION, RELAY_KEYS} from "../dist/protocol-schema.js";
import {serializeTable, tableFromReport} from "../scripts/gen-protocol-ids.mjs";

// Deliberately invented versions, provenance and wire IDs. Only the relay's
// report shape and selection keys come from production code.
export const profiles = [0, 1, 2].map(index => ({
    id: `fixture-${index + 1}`,
    protocolVersion: 1800 + index,
    javaVersion: 21,
    official: {serverSha1: String(index + 1).repeat(40)},
    relayProtocol: {loginLayoutVersion: LOGIN_LAYOUT_VERSION},
}));

export function fixtureReport(profile) {
    const report = {};
    for (const keys of Object.values(RELAY_KEYS)) {
        for (const [phase, direction, identifier] of Object.values(keys)) {
            report[phase] ??= {};
            const packets = report[phase][direction] ??= {};
            const base = 32 + 20 * (profile.protocolVersion - profiles[0].protocolVersion);
            packets[identifier] = {protocol_id: base + Object.keys(packets).length};
        }
    }
    return report;
}

export function tableFor(profile) {
    return tableFromReport(profile, fixtureReport(profile), profile.official.serverSha1);
}

export function writeFixtureRepository(root) {
    const versions = join(root, "port", "versions");
    const tables = join(root, "apps", "bridge", "protocols");
    mkdirSync(versions, {recursive: true});
    mkdirSync(tables, {recursive: true});
    for (const profile of profiles) {
        writeFileSync(join(versions, `${profile.id}.json`), JSON.stringify(profile));
        writeFileSync(join(tables, `${profile.protocolVersion}.json`), serializeTable(tableFor(profile)));
    }
    return tables;
}

export async function loadFixtureRuntime(directory) {
    const previous = process.env.GAIUS_BRIDGE_PROTOCOL_DIRECTORY;
    process.env.GAIUS_BRIDGE_PROTOCOL_DIRECTORY = directory;
    try {
        return await import("../dist/protocol.js");
    } finally {
        if (previous === undefined) delete process.env.GAIUS_BRIDGE_PROTOCOL_DIRECTORY;
        else process.env.GAIUS_BRIDGE_PROTOCOL_DIRECTORY = previous;
    }
}
