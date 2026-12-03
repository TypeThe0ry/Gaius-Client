import {execFileSync} from 'node:child_process';
import {readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';

const here = import.meta.dirname;
const profiles = ['1.21.11', '26.2', '26.3'];
const groups = ['oreHistorical', 'ore', 'light', 'mesher', 'noise', 'worldgen', 'features'];
const rationale = 'Conservative complete-class watch set includes constructors, static tables, private helpers and synthetic bodies in the mirrored subsystem.';
const kernels = [
    ['noise', [], true, rationale],
    ['mesher', ['noise'], true, rationale],
    ['light', [], true, rationale],
    ['worldgen', ['noise'], true, rationale],
    ['shaderxlat', [], false, 'GLSL translation uses the shader corpus, not a vanilla Java algorithm.'],
];

function positions(ranges) {
    if (!ranges) return [];
    const indexes = [];
    for (const range of ranges.split(' ')) {
        const match = /^(\d+)(?:-(\d+))?$/.exec(range);
        if (!match) throw new Error('Invalid watch selection range');
        const start = Number(match[1]);
        const end = Number(match[2] ?? match[1]);
        if (!(start > (indexes.at(-1) ?? -1) && end >= start && end < 65536)) {
            throw new Error('Invalid or overlapping watch selection range');
        }
        for (let index = start; index <= end; index++) indexes.push(index);
    }
    return indexes;
}

function declarations(jar, pin, indexes) {
    const executable = process.platform === 'win32' ? 'java.exe' : 'java';
    const java = process.env.GAIUS_JAVA_HOME ? join(process.env.GAIUS_JAVA_HOME, 'bin', executable) : executable;
    const result = execFileSync(java, ['-Xmx3g', join(here, 'ClassHasher.java'), '--inventory', jar, pin], {
        input: `${indexes.join('\n')}\n`, encoding: 'utf8', maxBuffer: 8 * 1024 * 1024,
    });
    return new Map(JSON.parse(result).map(([position, owner, methods]) => [position, {owner, methods}]));
}

const fields = (table, row) => `[[${table}]]\n` + Object.entries(row).map(([key, value]) => {
    const text = key === 'profiles' && row.kernel !== 'ore' && row.kernel !== 'features'
        ? `[${value.map(item => JSON.stringify(item)).join(', ')}]` : JSON.stringify(value);
    return `${key} = ${text}\n`;
}).join('');
const methodRow = (kernel, row) => fields('methods', {kernel, ...row});
const kernelRow = ([name, dependencies, mirrorsVanilla, rationale]) => fields('kernels', {
    name, dependencies, mirrorsVanilla, rationale,
});
const ordinalCompare = (a, b) => a < b ? -1 : a > b ? 1 : 0;
const methodCompare = (a, b) => ordinalCompare(a.owner, b.owner) || ordinalCompare(a.name, b.name)
    || ordinalCompare(a.descriptor, b.descriptor);
const oreCompare = (a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b), 'en');
const featuresKey = (row) => `features:${row.owner}#${row.name}${row.descriptor}`;
const featuresCompare = (a, b) => featuresKey(a).localeCompare(featuresKey(b), 'en');

export function report(merged) {
    // The original integration prepended 20-row batches of the historical ore group.
    const historical = [...merged.oreHistorical.values()].sort(oreCompare);
    const batches = [];
    for (let offset = 0; offset < historical.length; offset += 20) {
        batches.unshift(historical.slice(offset, offset + 20));
    }
    const base = ['schemaVersion = 1\n',
        ...batches.flat().map(row => methodRow('ore', row)),
        kernelRow(['ore', ['worldgen'], true,
            'Experimental ordered ore geometry and deterministic snapshot rules; complete feature and rule watch set.']),
        ...[...merged.ore.values()].sort(oreCompare).map(row => methodRow('ore', row)),
        ...kernels.map(kernelRow),
        ...groups.slice(2, 6).flatMap(kernel => [...merged[kernel].values()].sort(methodCompare)
            .map(row => methodRow(kernel, row))),
    ].join('\n');
    const features = [...merged.features.values()].sort(featuresCompare);
    if (!features.length) return base;
    const featuresBlock = '\n# BEGIN FEATURES MIRROR (mirror-methods.mjs)\n\n'
        + '[[kernels]]\nname = "features"\nprofiles = ["26.3"]\n'
        + 'dependencies = ["worldgen"]\nmirrorsVanilla = true\n'
        + 'rationale = "Decoration steps 6-10 including sculk; complete mirror-of class watch set and shared worldgen dependencies."\n'
        + features.map(row => '\n' + methodRow('features', row)).join('')
        + '# END FEATURES MIRROR\n';
    return base + featuresBlock;
}

export function generate(work, output) {
    const policy = JSON.parse(readFileSync(join(here, 'watch-selection.json'), 'utf8'));
    const merged = Object.fromEntries(groups.map(group => [group, new Map()]));
    for (const profile of profiles) {
        const {catalogSha256, classes} = policy[profile];
        const chosen = groups.map(group => [group, positions(classes[group])]);
        if (chosen[0][1].some(index => chosen[1][1].includes(index))) throw new Error('Overlapping ore groups');
        const indexes = [...new Set(chosen.flatMap(([, entries]) => entries))];
        const jar = join(work, profile, profile === '1.21.11' ? 'client-named.jar' : 'client-original.jar');
        const inventory = declarations(jar, catalogSha256, indexes);
        for (const [group, entries] of chosen) {
            for (const index of entries) {
                const {owner, methods} = inventory.get(index);
                for (const [name, descriptor] of methods) {
                    const key = JSON.stringify([owner, name, descriptor]);
                    const rows = merged[group];
                    if (!rows.has(key)) rows.set(key, {owner, name, descriptor, profiles: []});
                    rows.get(key).profiles.push(profile);
                }
            }
        }
    }
    writeFileSync(output, report(merged), {flag: 'wx', mode: 0o600});
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
    if (process.argv.length !== 4) throw new Error('Usage: node generate-watch.mjs <prepared-work> <output>');
    generate(process.argv[2], process.argv[3]);
}
