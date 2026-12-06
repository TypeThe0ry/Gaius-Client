// Original Gaius code (MIT). Offline smoke test with a staged site and the opt-in translator.
// node compute-test.mjs STAGED_SITE COMPUTE_WASM
import assert from 'node:assert/strict';
import {resolve} from 'node:path';
import {loadTools, compileCompute} from './pack-compile.mjs';
import core from './pack-core.js';
const [site, wasm] = process.argv.slice(2);
if (!site || !wasm) throw new Error('usage: node compute-test.mjs STAGED_SITE COMPUTE_WASM');
const tools = await loadTools(resolve(site), resolve(wasm));
const name = 'shaders/world0/begin.csh';
const files = {
  'shaders/shaders.properties': `#if MODE == 2
image.inputImage=inputTex red_integer r8ui unsigned_int true false 8 4
image.outputImage=outputTex red_integer r8ui unsigned_int false false 8 4
#else
program.world0/begin.enabled=false
#endif`,
  'shaders/config.glsl': '#define MODE 1\n#define DISPATCH_X 2\n',
  [name]: `#version 430 compatibility
#include "/config.glsl"
#if MODE == 2
layout(local_size_x=2) in;
const ivec3 workGroups = ivec3(DISPATCH_X,1,1);
uniform bool enabled = true;
uniform usampler2D inputTex;
readonly uniform uimage2D inputImage;
writeonly uniform uimage2D outputImage;
shared uint scratch[2];
void main() {
  uint i = gl_LocalInvocationIndex;
  ivec2 p = ivec2(gl_GlobalInvocationID.xy);
  scratch[i] = gl_LocalInvocationID.x + gl_WorkGroupID.x;
  barrier();
  if (enabled) imageStore(outputImage, p, uvec4(scratch[1u-i]) + imageLoad(inputImage,p) + texelFetch(inputTex,p,0));
}
#else
layout(local_size_x=1) in;
void main() {}
#endif`,
};
assert.equal(compileCompute(tools, files, name, {honorProgramEnabled:true}), null);
const result = compileCompute(tools, files, name, {defines:{MODE:2}, honorProgramEnabled:true});
assert.equal(result.stage, 'compute');
assert.deepEqual(result.dispatch, {relative:false, counts:[2,1,1]});
assert.deepEqual(result.localSize, [2,1,1]);
assert.equal(result.defaults.enabled, 1);
assert.deepEqual(result.images.get('inputImage').size, [8,4]);
assert(result.bindings.some(b => b.type === 'uniform' && b.binding === 0));
assert(result.bindings.some(b => b.type === 'texture' && b.name === 'inputTex' && b.sampleKind === 'uint'));
assert(result.bindings.some(b => b.type === 'storage-texture' && b.name === 'inputImage' && b.access === 'read' && b.format === 'r32uint'));
assert(result.bindings.some(b => b.type === 'storage-texture' && b.name === 'outputImage' && b.access === 'write' && b.format === 'r32uint'));
for (const token of ['@builtin(global_invocation_id)', '@builtin(local_invocation_id)', '@builtin(local_invocation_index)', '@builtin(workgroup_id)', 'var<workgroup>', 'workgroupBarrier()', 'textureLoad(', 'textureStore(']) assert(result.wgsl.includes(token), token);
const relative = {...files, [name]: files[name].replace('const ivec3 workGroups = ivec3(DISPATCH_X,1,1);', 'const vec2 workGroupsRender=vec2(0.5,0.25);')};
assert.deepEqual(compileCompute(tools,relative,name,{defines:{MODE:2}}).dispatch, {relative:true,counts:[0.5,0.25]});
const implicit = {...files, [name]: files[name].replace('const ivec3 workGroups = ivec3(DISPATCH_X,1,1);', '')};
assert.deepEqual(compileCompute(tools,implicit,name,{defines:{MODE:2}}).dispatch, {relative:true,counts:[1,1]});
console.log('compute translation, images, uniforms, dispatch and enable rules OK');

// Naga copies each nested branch result back to its parent phi after the inner if.
const ladder = `if (i == 0i) {
  phi_0_ = 10i;
} else {
  if (i == 1i) {
    phi_1_ = 20i;
  } else {
    if (i == 2i) {
      phi_2_ = 30i;
    } else {
      phi_2_ = 40i;
    }
    let _e2 = phi_2_;
    phi_1_ = _e2;
  }
  let _e1 = phi_1_;
  phi_0_ = _e1;
}`;
assert.equal(core.flattenElseLadders(ladder, 3), ladder);
const flattened = core.flattenElseLadders(ladder, 3, {phiTails: true});
assert.match(flattened, /var pk_branch_0 = 3u;/);
for (let i = 0; i < 3; i++) assert(flattened.includes(`if (pk_branch_0 == 3u && (i == ${i}i))`));
assert.match(flattened, /if \(pk_branch_0 == 3u\) \{\s*phi_2_ = 40i;/);
assert.match(flattened, /if \(pk_branch_0 >= 2u\) \{\s*let _e2 = phi_2_;\s*phi_1_ = _e2;\s*\}\s*if \(pk_branch_0 >= 1u\) \{\s*let _e1 = phi_1_;\s*phi_0_ = _e1;/);
const withScopedLet = ladder.replace('  if (i == 1i)', '  let scoped = i;\n  if (scoped == 1i)');
assert.equal(core.flattenElseLadders(withScopedLet, 3, {phiTails: true}), withScopedLet);
console.log('compute else ladder keeps conditional and reverse-order phi copies');
