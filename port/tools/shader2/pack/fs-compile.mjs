// Original Gaius code (MIT). Node entry point for the GAIUS_SHADER2 fullscreen compiler.
import {createRequire} from 'node:module';
export {loadTools} from './pack-compile.mjs';

const require = createRequire(import.meta.url);
export const {compileFullscreen, parseTargets, uniformTypes} = require('./fs-compile.js');
