import assert from "node:assert/strict";
import {mkdtempSync, mkdirSync, readFileSync, writeFileSync, rmSync, copyFileSync, existsSync} from "node:fs";
import {tmpdir} from "node:os";
import path from "node:path";
import {fileURLToPath} from "node:url";
import {spawnSync} from "node:child_process";
import test from "node:test";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const script = path.join(root, "port/native/build-wasm-variants.sh");
const required = ["GAIUS_TEST_WORLDGEN_DEFAULT_SIMD", "GAIUS_TEST_WORLDGEN_DEFAULT_BASELINE",
  "GAIUS_TEST_WORLDGEN_FEATURES_SIMD", "GAIUS_TEST_WORLDGEN_FEATURES_BASELINE"];

// Tiny stand-in for unrelated kernels; worldgen always uses the actual prebuilt ABI artifacts.
function unrelatedWasm() {
  const uleb = n => { const bytes = []; do { const b = n & 127; n >>>= 7; bytes.push(b | (n ? 128 : 0)); } while (n); return bytes; };
  const section = (id, bytes) => [id, ...uleb(bytes.length), ...bytes];
  const name = s => [...uleb(s.length), ...Buffer.from(s)];
  return Buffer.from([0,97,115,109,1,0,0,0,
    ...section(1,[1,96,0,0]), ...section(3,[2,0,0]), ...section(5,[1,0,1]),
    ...section(7,[3,...name("memory"),2,0,...name("alloc"),0,0,...name("run_test"),0,1]),
    ...section(10,[2,2,0,11,2,0,11])]);
}

test("explicit FEATURES variant isolates cargo targets and output, preserving default ABI", () => {
  for (const name of required) assert.ok(process.env[name], `set ${name} to an existing wasm artifact`);
  const scratch = mkdtempSync(path.join(tmpdir(), "gaius-features-variants-"));
  try {
    const bin = path.join(scratch,"bin"), target = path.join(scratch,"target"), log = path.join(scratch,"cargo.jsonl");
    mkdirSync(bin);
    writeFileSync(path.join(scratch,"unrelated.wasm"), unrelatedWasm());
    writeFileSync(path.join(bin,"rustup"), "#!/usr/bin/env bash\nprintf '%s\\n' wasm32-unknown-unknown\n", {mode:0o755});
    writeFileSync(path.join(bin,"cargo"), `#!${process.execPath}
const fs=require('fs'),path=require('path');
const args=process.argv.slice(2),out=process.env.CARGO_TARGET_DIR;
fs.appendFileSync(process.env.TEST_CARGO_LOG,JSON.stringify({args,target:out,flags:process.env.CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS})+'\\n');
const features=args.includes('gaius-worldgen-wasm/features-kernel'),variant=out.endsWith('-simd')?'SIMD':'BASELINE';
for(let i=0;i<args.length;i++) if(args[i]==='-p') {
 const crate=args[++i],file=path.join(out,'wasm32-unknown-unknown/release',crate.replaceAll('-','_')+'.wasm');
 fs.mkdirSync(path.dirname(file),{recursive:true});
 const source=crate==='gaius-worldgen-wasm'?process.env['GAIUS_TEST_WORLDGEN_'+(features?'FEATURES_':'DEFAULT_')+variant]:process.env.TEST_UNRELATED;
 fs.copyFileSync(source,file);
}
`, {mode:0o755});
    const env = {...process.env,PATH:`${bin}:${process.env.PATH}`,CARGO_TARGET_DIR:target,
      TEST_CARGO_LOG:log,TEST_UNRELATED:path.join(scratch,"unrelated.wasm")};
    const run = args => spawnSync("bash",[script,...args],{cwd:root,env,encoding:"utf8",timeout:30000});
    const success = args => { const result=run(args); assert.equal(result.status,0,result.stdout+result.stderr); return result; };
    const calls = () => existsSync(log)?readFileSync(log,"utf8").trim().split("\n").filter(Boolean).map(JSON.parse):[];
    success([]);
    const defaultDir=path.join(target,"kernels"), defaultText=readFileSync(path.join(defaultDir,"kernels.json"),"utf8");
    const original=JSON.parse(defaultText);
    assert.deepEqual(original.kernels.worldgen.kinds,["biomes","load_generator","ore","surface","terrain"]);
    assert.equal(calls().length,2);
    for(const [i,call] of calls().entries()) {
      assert.equal(call.args.includes("--features"),false);
      assert.equal(call.target,path.join(target,`wasm-${i===0?"simd":"baseline"}`));
    }
    success(["--features-kernel"]);
    const featureDir=path.join(target,"kernels-features"), feature=JSON.parse(readFileSync(path.join(featureDir,"kernels.json")));
    assert.deepEqual(feature.kernels.worldgen.kinds,["biomes","features","load_features","load_generator","ore","placement","surface","terrain"]);
    assert.equal(feature.kernels.worldgen.crate,"gaius-worldgen-wasm");
    assert.deepEqual(Object.keys(feature.kernels),Object.keys(original.kernels));
    for(const name of Object.keys(original.kernels)) if(name!=="worldgen") assert.deepEqual(feature.kernels[name],original.kernels[name]);
    for(const [i,call] of calls().slice(2).entries()) {
      assert.deepEqual(call.args.slice(-2),["--features","gaius-worldgen-wasm/features-kernel"]);
      assert.equal(call.target,path.join(target,`wasm-features-${i===0?"simd":"baseline"}`));
    }
    assert.equal(readFileSync(path.join(defaultDir,"kernels.json"),"utf8"),defaultText);
    for(const [dir,kinds] of [[defaultDir,10],[featureDir,13]]) for(const variant of ["simd","baseline"]) {
      const bytes=readFileSync(path.join(dir,`worldgen.${variant}.wasm`));
      const module=new WebAssembly.Module(bytes);
      assert.equal(WebAssembly.Module.exports(module).length,kinds);
      assert.deepEqual(WebAssembly.Module.imports(module),[]);
      const expected=process.env[`GAIUS_TEST_WORLDGEN_${dir===defaultDir?"DEFAULT":"FEATURES"}_${variant.toUpperCase()}`];
      assert.deepEqual(bytes,readFileSync(expected));
    }
    const before=calls().length;
    for(const args of [["--features-kernel","--out",defaultDir],["--out",defaultDir,"--features-kernel"],
      ["--features-kernel","--out",path.join(defaultDir,".")]]) {
      const result=run(args); assert.notEqual(result.status,0); assert.match(result.stderr,/must differ/);
    }
    const custom=path.join(scratch,"custom"); mkdirSync(custom);
    copyFileSync(path.join(defaultDir,"kernels.json"),path.join(custom,"kernels.json"));
    const rejected=run(["--features-kernel","--out",custom]);
    assert.notEqual(rejected.status,0); assert.match(rejected.stderr,/default or unrecognized/);
    const unknown=path.join(scratch,"unknown"); mkdirSync(unknown);
    copyFileSync(process.env.GAIUS_TEST_WORLDGEN_DEFAULT_SIMD,path.join(unknown,"worldgen.simd.wasm"));
    assert.notEqual(run(["--features-kernel","--out",unknown]).status,0);
    assert.equal(calls().length,before,"rejected output must not invoke cargo");
    success(["--out",featureDir,"--features-kernel"]);
    success(["--features-kernel","--out",path.join(scratch,"new-custom")]);
    assert.notEqual(run(["--unknown"]).status,0);
    assert.notEqual(run(["--out"]).status,0);
    assert.equal(readFileSync(path.join(defaultDir,"kernels.json"),"utf8"),defaultText);
    if(process.env.GAIUS_VARIANTS_RESULT) {
      const output=process.env.GAIUS_VARIANTS_RESULT; mkdirSync(output,{recursive:true});
      writeFileSync(path.join(output,"kernels.default.json"),defaultText);
      writeFileSync(path.join(output,"kernels.features.json"),JSON.stringify(feature,null,2)+"\n");
      writeFileSync(path.join(output,"cargo-contracts.json"),JSON.stringify(calls(),null,2)+"\n");
    }
    console.log("FEATURES_VARIANTS PASS defaultExports=10 featuresExports=13 imports=0 defaultUntouched=true unrelatedUnchanged=true cargoMock=true");
  } finally { rmSync(scratch,{recursive:true,force:true}); }
});
