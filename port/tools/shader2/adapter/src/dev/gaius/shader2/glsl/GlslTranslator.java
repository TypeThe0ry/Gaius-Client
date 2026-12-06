// minecraft-web by chiikabu (https://github.com/chiikabu)

// Modified by Gaius: package renamed to dev.gaius.shader2.glsl; see NOTICE (portions derived from chiikabu/webcraft, Apache-2.0).
package dev.gaius.shader2.glsl;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * Rewrites preprocessed shader pack GLSL (any desktop version, compatibility or Iris 1.17+ core
 * profile) as GLSL ES 3.00 for WebGL2.
 *
 * <p>Input is the output of {@link GlslPreprocessor}: macro-expanded, no comments, no directives.
 * Handles legacy fixed-function attributes/matrices, Iris 1.17+ core profile attributes/uniforms,
 * desktop layout stripping, interface block flattening, unsized arrays & C-style aggregate
 * initializers, double->float lowering, auto-{@code flat} integer varyings, legacy texture/shadow
 * & derivative rewrites, fragment output location assignment, global initializer hoisting, and
 * bit-exact GLSL 4.x polyfills.
 */
public final class GlslTranslator {
	private GlslTranslator() {
	}

	public static final class Output {
		public String source;
		/** Number of fragment outputs (max location + 1), 0 for vertex shaders. */
		public int fragOutputs;
		/** Fragment output variable name per location (for RENDERTARGETS mapping). */
		public final Map<Integer, String> outputsByLocation = new LinkedHashMap<>();
		/** Fragment output GLSL base type per location (vec4, vec3, ivec4, uvec4, float, ...). */
		public final Map<Integer, String> outputTypesByLocation = new LinkedHashMap<>();
		public final List<String> notes = new ArrayList<>();
		/** World vertex shaders: statements run before the pack's main (block id, tangent, core attrs). */
		public String vertexInit = "";
	}

	/** Enables GL_ANGLE_multi_draw + Web263SectionTable in terrain/water/shadow vertex shaders when available. */
	public static boolean terrainMultiDraw = true;
	/** Enables upfront conservative int->float coercion to eliminate first-pass ES 3.00 compile retries. */
	public static boolean upfrontIntCoercion = true;

	private static final class Repl {
		final String text;
		final String decl;

		Repl(final String text, final String decl) {
			this.text = text;
			this.decl = decl;
		}
	}

	/** Fast single-pass identifier lookup table with 128-bit first-char mask and length bounds. */
	private static final class IdentMap {
		final Map<String, Repl> map = new HashMap<>();
		long firstLo;
		long firstHi;
		int minLen = Integer.MAX_VALUE;
		int maxLen = 0;

		IdentMap put(final String key, final String repl) {
			return put(key, repl, null);
		}

		IdentMap put(final String key, final String repl, final String decl) {
			this.map.put(key, new Repl(repl, decl));
			char c = key.charAt(0);
			if (c < 64) {
				this.firstLo |= 1L << c;
			} else if (c < 128) {
				this.firstHi |= 1L << (c - 64);
			}
			int len = key.length();
			if (len < this.minLen) {
				this.minLen = len;
			}
			if (len > this.maxLen) {
				this.maxLen = len;
			}
			return this;
		}

		boolean hasFirstChar(final char c) {
			if (c < 64) {
				return (this.firstLo & (1L << c)) != 0L;
			}
			if (c < 128) {
				return (this.firstHi & (1L << (c - 64))) != 0L;
			}
			return false;
		}
	}

	/**
	 * Identifiers that are reserved keywords in ES 3.00 (excluding double/dvec* which are lowered
	 * to float/vec*, and packed/shared which are valid ES 3.00 layout qualifiers).
	 */
	private static final String[] RENAMED_IDENTIFIERS = {
		"input", "output", "filter", "sample", "active", "common", "partition", "resource", "union", "enum",
		"typedef", "template", "this", "goto", "inline", "noinline", "volatile", "public", "static",
		"extern", "external", "interface", "long", "short", "half", "fixed", "unsigned", "sizeof",
		"cast", "namespace", "using", "superp", "buffer", "coherent",
		"readonly", "writeonly", "restrict", "subroutine", "patch"
	};

	private static final IdentMap RENAMED_IDENT_MAP = new IdentMap();
	static {
		for (String id : RENAMED_IDENTIFIERS) {
			RENAMED_IDENT_MAP.put(id, id + "_");
		}
	}

	/** ES 3.00 built-in functions that GLSL 1.20 did not have; packs written for 1.20 define their own. */
	private static final String[] NEW_BUILTINS_FOR_OLD_VERSIONS = {
		"round", "roundEven", "trunc", "inverse", "transpose", "determinant", "outerProduct", "isnan", "isinf",
		"sinh", "cosh", "tanh", "asinh", "acosh", "atanh", "modf", "texelFetch", "textureSize",
		"floatBitsToInt", "floatBitsToUint", "intBitsToFloat", "uintBitsToFloat", "packHalf2x16", "unpackHalf2x16",
		"packUnorm2x16", "unpackUnorm2x16", "packSnorm2x16", "unpackSnorm2x16", "textureLod", "textureGrad",
		"textureOffset", "textureProj", "textureLodOffset", "texelFetchOffset", "textureGradOffset"
	};

	private static final Pattern[] NEW_BUILTIN_DEF_PATTERNS = new Pattern[NEW_BUILTINS_FOR_OLD_VERSIONS.length];
	private static final Pattern[] NEW_BUILTIN_CALL_PATTERNS = new Pattern[NEW_BUILTINS_FOR_OLD_VERSIONS.length];
	static {
		for (int i = 0; i < NEW_BUILTINS_FOR_OLD_VERSIONS.length; i++) {
			String fn = NEW_BUILTINS_FOR_OLD_VERSIONS[i];
			NEW_BUILTIN_DEF_PATTERNS[i] = Pattern.compile(
				"\\b(?:void|float|int|uint|bool|[iu]?vec[234]|mat[234](?:x[234])?)\\s+" + fn + "\\s*\\(");
			NEW_BUILTIN_CALL_PATTERNS[i] = Pattern.compile("\\b" + fn + "(\\s*\\()");
		}
	}

	private static final IdentMap SIMPLE_FUNC_MAP = new IdentMap();
	static {
		String[][] pairs = {
			{"texture2DLodEXT", "textureLod"}, {"texture2DLod", "textureLod"},
			{"texture2DGradARB", "textureGrad"}, {"texture2DGradEXT", "textureGrad"}, {"texture2DGrad", "textureGrad"},
			{"texture2DOffset", "textureOffset"}, {"texture2DLodOffset", "textureLodOffset"}, {"texture2DGradOffset", "textureGradOffset"},
			{"texture2DProjLod", "textureProjLod"}, {"texture2DProj", "textureProj"}, {"texture2DRect", "texture"},
			{"texture3DLod", "textureLod"}, {"texture3D", "texture"},
			{"textureCubeLodEXT", "textureLod"}, {"textureCubeLod", "textureLod"}, {"textureCube", "texture"},
			{"texture2D", "texture"}, {"texture1D", "texture"},
			{"texelFetch2DOffset", "texelFetchOffset"}, {"texelFetch2D", "texelFetch"}, {"texelFetch3D", "texelFetch"},
			{"textureSize2D", "textureSize"},
			{"dFdxFine", "dFdx"}, {"dFdyFine", "dFdy"}, {"dFdxCoarse", "dFdx"}, {"dFdyCoarse", "dFdy"},
			{"fwidthFine", "fwidth"}, {"fwidthCoarse", "fwidth"}
		};
		for (String[] pair : pairs) {
			SIMPLE_FUNC_MAP.put(pair[0], pair[1]);
		}
	}

	// Cached compiled Patterns (no Pattern.compile in hot paths)
	private static final Pattern FRAG_DATA = Pattern.compile("\\bgl_FragData\\s*\\[\\s*(\\d+)\\s*\\]");
	private static final Pattern FRAG_COLOR = Pattern.compile("\\bgl_FragColor\\b");
	private static final Pattern TEX_COORD = Pattern.compile("\\bgl_TexCoord\\s*\\[\\s*(\\d+)\\s*\\]");
	private static final Pattern TEXTURE_MATRIX_CONST = Pattern.compile("\\bgl_TextureMatrix\\s*\\[\\s*(\\d+)\\s*\\]");
	private static final Pattern TEXTURE_MATRIX_DYN = Pattern.compile("\\bgl_TextureMatrix\\s*\\[");
	private static final Pattern FTRANSFORM = Pattern.compile("\\bftransform\\s*\\(\\s*\\)");
	private static final Pattern MAIN_DECL = Pattern.compile("\\bvoid\\s+main\\s*\\(\\s*(?:void\\s*)?\\)\\s*\\{");
	private static final Pattern WRAPPER_MAIN_DECL = Pattern.compile(
		"\\bvoid\\s+(?:iris_pack_main|iris_alphaMain|iris_fixedMain|iris_markMain)\\s*\\(\\s*(?:void\\s*)?\\)\\s*\\{");
	private static final Pattern SAMPLER_TEXTURE_DECL = Pattern.compile("\\bsampler\\w*\\s+texture\\s*[;,=]");
	private static final Pattern VAR_TEXTURE_DECL = Pattern.compile(
		"\\b(?:float|int|uint|bool|[iub]?vec[234]|mat[234](?:x[234])?)\\s+(?:[\\w\\[\\]]+\\s*,\\s*)*texture\\b(?!\\s*\\()");
	private static final Pattern BARE_TEXTURE_IDENT = Pattern.compile("(?<!\\.)\\btexture\\b(?!\\s*\\()");
	private static final Pattern SMOOTH_VAR_DECL = Pattern.compile("\\b(?:float|int|vec[234]|bool|ivec[234])\\s+smooth\\b");
	private static final Pattern FLAT_VAR_DECL = Pattern.compile("\\b(?:float|int|vec[234]|bool|ivec[234])\\s+flat\\b");
	private static final Pattern DOUBLE_VAR_DECL = Pattern.compile("\\b(?:float|int|vec[234]|bool|ivec[234])\\s+double\\b");
	private static final Pattern DOUBLE_TYPE_USE = Pattern.compile("\\b(double|dvec[234]|dmat[234](?:x[234])?)\\b");
	private static final Pattern DOUBLE_LITERAL_SUFFIX = Pattern.compile("(\\b(?:\\d+(?:\\.\\d*)?|\\.\\d+)(?:[eE][-+]?\\d+)?)[lL][fF]\\b");
	private static final Pattern SHADOW_SAMPLER_DECL = Pattern.compile("\\bsampler(?:2D|Cube|2DArray)Shadow\\s+(\\w+)\\b");
	private static final Pattern LAYOUT_BLOCK = Pattern.compile("\\blayout\\s*\\(([^)]*)\\)");
	private static final Pattern DESKTOP_LAYOUT_QUAL = Pattern.compile(
		"\\b(?:binding|index|offset|align|xfb_buffer|xfb_offset|xfb_stride)\\s*=\\s*[^,]+|"
		+ "\\b(?:early_fragment_tests|depth_any|depth_greater|depth_less|depth_unchanged|origin_upper_left|pixel_center_integer|"
		+ "rgba32f|rgba16f|rg32f|rg16f|r11f_g11f_b10f|r32f|r16f|rgba16|rgb10_a2|rgba8|rg16|rg8|r16|r8|"
		+ "rgba16_snorm|rgba8_snorm|rg16_snorm|rg8_snorm|r16_snorm|r8_snorm|"
		+ "rgba32i|rgba16i|rgba8i|rg32i|rg16i|rg8i|r32i|r16i|r8i|"
		+ "rgba32ui|rgba16ui|rgb10_a2ui|rgba8ui|rg32ui|rg16ui|rg8ui|r32ui|r16ui|r8ui)\\b");
	private static final Pattern EMPTY_IN_OUT_STMT = Pattern.compile(
		"(?m)^[ \\t]*(?:in\\s*;|out\\s+float\\s+gl_FragDepth\\s*;|in\\s+vec4\\s+gl_FragCoord\\s*;)");
	private static final Pattern INTERFACE_BLOCK = Pattern.compile(
		"(?:layout\\s*\\([^)]*\\)\\s*)?((?:(?:flat|smooth|noperspective|centroid|invariant)\\s+)*)(in|out)\\s+(\\w+)\\s*\\{([^}]*)\\}\\s*(\\w+)?\\s*;");
	private static final Pattern MEMBER_DECL = Pattern.compile(
		"^((?:(?:flat|smooth|noperspective|centroid|invariant|highp|mediump|lowp)\\s+)*)(\\w+)\\s+(.+);$");
	private static final Pattern UNSIZED_CTOR = Pattern.compile("\\b([A-Za-z_]\\w*)\\s*\\[\\s*\\]\\s*\\(");
	private static final Pattern UNSIZED_DECL_AFTER = Pattern.compile(
		"\\b((?:(?:const|highp|mediump|lowp)\\s+)*)(\\w+)\\s+(\\w+)\\s*\\[\\s*\\]\\s*=\\s*\\2\\s*\\[\\s*([^\\]]+)\\s*\\]");
	private static final Pattern UNSIZED_DECL_BEFORE = Pattern.compile(
		"\\b((?:(?:const|highp|mediump|lowp)\\s+)*)(\\w+)\\s*\\[\\s*\\]\\s+(\\w+)\\s*=\\s*\\2\\s*\\[\\s*([^\\]]+)\\s*\\]");
	private static final Pattern BRACE_INIT_DECL = Pattern.compile(
		"((?:(?:const|highp|mediump|lowp)\\s+)*)(\\w+)\\s*(?:\\[([^\\]]*)\\]\\s*)?(\\w+)\\s*(?:\\[([^\\]]*)\\]\\s*)?=\\s*\\{");
	private static final Pattern STAGE_VARYING_STMT = Pattern.compile(
		"^((?:layout\\s*\\([^)]*\\)\\s*)?)((?:(?:flat|smooth|noperspective|centroid|invariant|highp|mediump|lowp)\\s+)*)(in|out)\\s+(?:(?:highp|mediump|lowp)\\s+)?(\\w+)\\s+(.+);$");
	private static final Pattern LOCATION_QUAL = Pattern.compile("location\\s*=\\s*(\\d+)");
	private static final Pattern UNIFORM_INIT = Pattern.compile(
		"(\\buniform\\s+(?:(?:highp|mediump|lowp)\\s+)?\\w+\\s+\\w+(?:\\s*\\[[^\\]]*\\])?)\\s*=\\s*[^;]+;");
	private static final Pattern CORE_UNIFORM_DECL = Pattern.compile(
		"(?m)^[ \\t]*uniform\\s+(?:(?:highp|mediump|lowp)\\s+)?(vec3|vec4|mat3|mat4)\\s+([^;]+);");
	private static final Set<String> CORE_UNIFORM_NAMES = new HashSet<>(Arrays.asList(
		"chunkOffset", "modelViewMatrix", "modelViewMatrixInverse", "projectionMatrix", "projectionMatrixInverse",
		"modelViewProjectionMatrix", "normalMatrix", "textureMatrix", "colorModulator", "iris_ColorModulator"));
	private static final String[] AUTO_CORE_UNIFORMS = {
		"chunkOffset", "modelViewMatrix", "modelViewMatrixInverse", "projectionMatrix", "projectionMatrixInverse",
		"modelViewProjectionMatrix", "normalMatrix", "textureMatrix", "colorModulator"
	};
	private static final String[][] AUTO_CORE_VERTEX_ATTRS = {
		{"vaPosition", "vec3"},
		{"vaColor", "vec4"},
		{"vaUV0", "vec2"},
		{"vaUV1", "ivec2"},
		{"vaUV2", "ivec2"},
		{"vaNormal", "vec3"}
	};
	private static final Pattern IMAGE_DECL = Pattern.compile("(?m)^[ \\t]*(?:layout\\s*\\([^)]*\\)\\s*)?"
		+ "(?:(?:writeonly|readonly|coherent|restrict|volatile|highp|mediump|lowp|uniform)\\s+)+([iu]?)image(?:1D|2D|3D|Cube|2DArray|Buffer|2DRect)\\w*\\s+(\\w+)\\s*;");
	private static final Pattern IMAGE_CALL = Pattern.compile("\\b(imageStore|imageLoad|imageAtomic\\w+|imageSize)\\s*\\(\\s*(\\w+)");
	private static final Pattern TYPE_START = Pattern.compile(
		"^(?:(?:highp|mediump|lowp|const)\\s+)*(?:float|int|uint|bool|[iub]?vec[234]|mat[234](?:x[234])?|[A-Z]\\w*)\\b");
	private static final Pattern ARRAY_SUFFIX = Pattern.compile("\\[.*$");
	private static final Pattern ARRAY_SIZE = Pattern.compile("^(\\w+)\\s*(?:\\[\\s*(\\d+)\\s*\\])?");

	private static final Map<String, Pattern> CALL_PATTERNS = new HashMap<>();

	private static Pattern callPattern(final String name) {
		Pattern p = CALL_PATTERNS.get(name);
		if (p == null) {
			p = Pattern.compile("\\b" + name + "\\s*\\(");
			CALL_PATTERNS.put(name, p);
		}
		return p;
	}

	private static final String[] HEADER_SAMPLERS = {
		"sampler2D", "sampler3D", "samplerCube", "sampler2DShadow", "sampler2DArray",
		"isampler2D", "usampler2D", "isampler3D", "usampler3D",
		"isamplerCube", "usamplerCube", "isampler2DArray", "usampler2DArray",
		"sampler2DArrayShadow", "samplerCubeShadow"
	};

	private static final String HEADER_PREFIX;
	private static final String HEADER_PREFIX_MULTIDRAW;
	static {
		StringBuilder header = new StringBuilder();
		header.append("precision highp float;\nprecision highp int;\n");
		for (String sampler : HEADER_SAMPLERS) {
			header.append("precision highp ").append(sampler).append(";\n");
		}
		String prec = header.toString();
		HEADER_PREFIX = "#version 300 es\n" + prec;
		HEADER_PREFIX_MULTIDRAW = "#version 300 es\n#extension GL_ANGLE_multi_draw : require\n" + prec;
	}

	private static final String GBUFFERS_VERTEX_DECLS =
		"layout(std140) uniform iris_Globals { ivec3 iris_CameraBlockPos; float iris_GlintAlpha;"
		+ " vec3 iris_CameraOffset; float iris_GameTime; vec2 iris_ScreenSize; int iris_MenuBlurRadius; int iris_UseRgss; };\n"
		+ "layout(std140) uniform iris_ChunkSection { ivec3 iris_ChunkPosition; float iris_ChunkVisibility; };\n"
		+ "in vec3 iris_Position;\n"
		+ "vec3 iris_chunkOffset() { return vec3(iris_ChunkPosition - iris_CameraBlockPos) + iris_CameraOffset; }\n";

	private static final String GBUFFERS_VERTEX_DECLS_MULTIDRAW =
		"layout(std140) uniform iris_Globals { ivec3 iris_CameraBlockPos; float iris_GlintAlpha;"
		+ " vec3 iris_CameraOffset; float iris_GameTime; vec2 iris_ScreenSize; int iris_MenuBlurRadius; int iris_UseRgss; };\n"
		+ "layout(std140) uniform iris_ChunkSection { ivec3 iris_ChunkPosition; float iris_ChunkVisibility; };\n"
		+ "layout(std140) uniform Web263SectionTable { ivec4 web263Rows[1024]; };\n"
		+ "in vec3 iris_Position;\n"
		+ "vec3 iris_chunkOffset() { return vec3(web263Rows[gl_DrawID].xyz - iris_CameraBlockPos) + iris_CameraOffset; }\n";

	private static final String GBUFFERS_VERTEX_DECLS_WEBGPU_INSTANCED =
		"layout(std140) uniform iris_Globals { ivec3 iris_CameraBlockPos; float iris_GlintAlpha;"
		+ " vec3 iris_CameraOffset; float iris_GameTime; vec2 iris_ScreenSize; int iris_MenuBlurRadius; int iris_UseRgss; };\n"
		+ "layout(location = 0) in vec3 iris_Position;\n"
		+ "layout(location = 1) in vec4 iris_Color;\n"
		+ "layout(location = 2) in vec2 iris_UV0;\n"
		+ "layout(location = 3) in ivec2 iris_UV2i;\n"
		+ "layout(location = 4) in ivec3 iris_ChunkPosition;\n"
		+ "layout(location = 5) in float iris_ChunkVisibility;\n"
		+ "vec3 iris_chunkOffset() { return vec3(iris_ChunkPosition - iris_CameraBlockPos) + iris_CameraOffset; }\n";

	private static final String GBUFFERS_VERTEX_DECLS_WEBGPU_SEPARATE =
		"layout(std140) uniform iris_Globals { ivec3 iris_CameraBlockPos; float iris_GlintAlpha;"
		+ " vec3 iris_CameraOffset; float iris_GameTime; vec2 iris_ScreenSize; int iris_MenuBlurRadius; int iris_UseRgss; };\n"
		+ "layout(std140) uniform iris_ChunkSection { ivec3 iris_ChunkPosition; float iris_ChunkVisibility; };\n"
		+ "layout(location = 0) in vec3 iris_Position;\n"
		+ "layout(location = 1) in vec4 iris_Color;\n"
		+ "layout(location = 2) in vec2 iris_UV0;\n"
		+ "layout(location = 3) in ivec2 iris_UV2i;\n"
		+ "vec3 iris_chunkOffset() { return vec3(iris_ChunkPosition - iris_CameraBlockPos) + iris_CameraOffset; }\n";

	// Exact std140 field order verified from assets/minecraft/shaders/include/dynamictransforms.glsl
	private static final String DYNAMIC_TRANSFORMS_UBO =
		"layout(std140) uniform iris_DynamicTransforms { mat4 iris_DynModelViewMat; mat4 iris_DynTextureMat; vec4 iris_DynColorModulator; vec3 iris_DynModelOffset; };\n";
	private static final String ENTITY_MODEL_VIEW_DECL =
		DYNAMIC_TRANSFORMS_UBO
		+ "uniform mat4 iris_CameraBob;\n"
		+ "mat4 iris_entityModelView() { return iris_CameraBob * iris_DynModelViewMat; }\n";
	private static final String DYN_NORMAL_MATRIX_FN =
		"mat3 iris_dynNormalMatrix() { mat3 m = mat3(iris_entityModelView()); return abs(determinant(m)) > 1e-8 ? transpose(inverse(m)) : mat3(1.0); }\n";

	private static final String ENTITY_VERTEX_DECLS =
		DYNAMIC_TRANSFORMS_UBO
		+ "in vec3 iris_Position;\nin ivec2 iris_UV2i;\nin vec3 iris_Normal;\n"
		+ "vec4 iris_entityTangent() { float l = dot(iris_Normal, iris_Normal);\n"
		+ "  vec3 n = l > 1e-8 ? iris_Normal * inversesqrt(l) : vec3(0.0, 1.0, 0.0);\n"
		+ "  vec3 t = abs(n.y) > 0.9 ? vec3(1.0, 0.0, 0.0) : normalize(cross(vec3(0.0, 1.0, 0.0), n));\n"
		+ "  return vec4(t, n.y < -0.9 ? -1.0 : 1.0); }\n";

	private static final String ENTITY_VERTEX_DECLS_WEBGPU =
		DYNAMIC_TRANSFORMS_UBO
		+ "layout(location = 0) in vec3 iris_Position;\n"
		+ "layout(location = 1) in vec4 iris_Color;\n"
		+ "layout(location = 2) in vec2 iris_UV0;\n"
		+ "layout(location = 3) in ivec2 iris_UV2i;\n"
		+ "layout(location = 4) in vec3 iris_Normal;\n"
		+ "vec4 iris_entityTangent() { float l = dot(iris_Normal, iris_Normal);\n"
		+ "  vec3 n = l > 1e-8 ? iris_Normal * inversesqrt(l) : vec3(0.0, 1.0, 0.0);\n"
		+ "  vec3 t = abs(n.y) > 0.9 ? vec3(1.0, 0.0, 0.0) : normalize(cross(vec3(0.0, 1.0, 0.0), n));\n"
		+ "  return vec4(t, n.y < -0.9 ? -1.0 : 1.0); }\n";

	private static final String BLOCK_TAG_DECLS =
		"in ivec2 iris_UV2i;\n"
		+ "uniform highp sampler2D iris_BlockIdTable;\n"
		+ "vec3 iris_faceNormal() { int f = (iris_UV2i.x >> 8) & 7;\n"
		+ "  return f == 1 ? vec3(0.0, -1.0, 0.0) : f == 3 ? vec3(0.0, 0.0, -1.0) : f == 4 ? vec3(0.0, 0.0, 1.0)\n"
		+ "    : f == 5 ? vec3(-1.0, 0.0, 0.0) : f == 6 ? vec3(1.0, 0.0, 0.0) : vec3(0.0, 1.0, 0.0); }\n"
		+ "float iris_blockId() { int i = ((iris_UV2i.x >> 11) & 31) | (((iris_UV2i.y >> 8) & 255) << 5);\n"
		+ "  if (i == 0) { return -1.0; }\n"
		+ "  ivec4 b = ivec4(texelFetch(iris_BlockIdTable, ivec2(i & 255, i >> 8), 0) * 255.0 + 0.5);\n"
		+ "  return float(b.r | (b.g << 8) | (b.b << 16)); }\n"
		+ "vec4 iris_tangent() { vec3 n = iris_faceNormal();\n"
		+ "  return vec4(abs(n.y) > 0.5 ? vec3(1.0, 0.0, 0.0) : abs(n.x) > 0.5 ? vec3(0.0, 0.0, -n.x) : vec3(n.z, 0.0, 0.0), n.y < -0.5 ? -1.0 : 1.0); }\n";

	private static final IdentMap GBUFFERS_ENTITY_FRAG_MAP = new IdentMap()
		.put("gl_ModelViewProjectionMatrixInverseTranspose",
			"transpose(inverse(iris_entityModelView()) * iris_gbProjectionInverse)",
			ENTITY_MODEL_VIEW_DECL + "uniform mat4 iris_gbProjectionInverse;\n")
		.put("gl_ModelViewProjectionMatrixInverse",
			"(inverse(iris_entityModelView()) * iris_gbProjectionInverse)",
			ENTITY_MODEL_VIEW_DECL + "uniform mat4 iris_gbProjectionInverse;\n")
		.put("gl_ModelViewProjectionMatrixTranspose",
			"transpose(iris_gbProjection * iris_entityModelView())",
			ENTITY_MODEL_VIEW_DECL + "uniform mat4 iris_gbProjection;\n")
		.put("gl_ModelViewProjectionMatrix",
			"(iris_gbProjection * iris_entityModelView())",
			ENTITY_MODEL_VIEW_DECL + "uniform mat4 iris_gbProjection;\n")
		.put("gl_ModelViewMatrixInverseTranspose",
			"transpose(inverse(iris_entityModelView()))", ENTITY_MODEL_VIEW_DECL)
		.put("gl_ProjectionMatrixInverseTranspose",
			"transpose(iris_gbProjectionInverse)", "uniform mat4 iris_gbProjectionInverse;\n")
		.put("gl_ModelViewMatrixInverse",
			"inverse(iris_entityModelView())", ENTITY_MODEL_VIEW_DECL)
		.put("gl_ProjectionMatrixInverse",
			"iris_gbProjectionInverse", "uniform mat4 iris_gbProjectionInverse;\n")
		.put("gl_ModelViewMatrixTranspose",
			"transpose(iris_entityModelView())", ENTITY_MODEL_VIEW_DECL)
		.put("gl_ProjectionMatrixTranspose",
			"transpose(iris_gbProjection)", "uniform mat4 iris_gbProjection;\n")
		.put("gl_ModelViewMatrix", "iris_entityModelView()", ENTITY_MODEL_VIEW_DECL)
		.put("gl_ProjectionMatrix", "iris_gbProjection", "uniform mat4 iris_gbProjection;\n")
		.put("gl_NormalMatrix", "iris_dynNormalMatrix()", ENTITY_MODEL_VIEW_DECL + DYN_NORMAL_MATRIX_FN)
		.put("iris_ColorModulator", "iris_DynColorModulator", DYNAMIC_TRANSFORMS_UBO);

	private static final IdentMap GBUFFERS_ENTITY_VERT_MAP = new IdentMap();
	private static final IdentMap GBUFFERS_TERRAIN_FRAG_MAP = new IdentMap()
		.put("gl_ModelViewProjectionMatrixInverseTranspose",
			"transpose(iris_gbModelViewInverse * iris_gbProjectionInverse)",
			"uniform mat4 iris_gbModelViewInverse;\nuniform mat4 iris_gbProjectionInverse;\n")
		.put("gl_ModelViewProjectionMatrixInverse",
			"(iris_gbModelViewInverse * iris_gbProjectionInverse)",
			"uniform mat4 iris_gbModelViewInverse;\nuniform mat4 iris_gbProjectionInverse;\n")
		.put("gl_ModelViewProjectionMatrixTranspose",
			"transpose(iris_gbModelViewProjection)",
			"uniform mat4 iris_gbModelViewProjection;\n")
		.put("gl_ModelViewProjectionMatrix",
			"iris_gbModelViewProjection",
			"uniform mat4 iris_gbModelViewProjection;\n")
		.put("gl_ModelViewMatrixInverseTranspose",
			"transpose(iris_gbModelViewInverse)", "uniform mat4 iris_gbModelViewInverse;\n")
		.put("gl_ProjectionMatrixInverseTranspose",
			"transpose(iris_gbProjectionInverse)", "uniform mat4 iris_gbProjectionInverse;\n")
		.put("gl_ModelViewMatrixInverse",
			"iris_gbModelViewInverse", "uniform mat4 iris_gbModelViewInverse;\n")
		.put("gl_ProjectionMatrixInverse",
			"iris_gbProjectionInverse", "uniform mat4 iris_gbProjectionInverse;\n")
		.put("gl_ModelViewMatrixTranspose",
			"transpose(iris_gbModelView)", "uniform mat4 iris_gbModelView;\n")
		.put("gl_ProjectionMatrixTranspose",
			"transpose(iris_gbProjection)", "uniform mat4 iris_gbProjection;\n")
		.put("gl_ModelViewMatrix", "iris_gbModelView", "uniform mat4 iris_gbModelView;\n")
		.put("gl_ProjectionMatrix", "iris_gbProjection", "uniform mat4 iris_gbProjection;\n")
		.put("gl_NormalMatrix", "iris_gbNormalMatrix", "uniform mat3 iris_gbNormalMatrix;\n");

	private static final IdentMap GBUFFERS_TERRAIN_VERT_MAP = new IdentMap();
	private static final IdentMap FIXED_VERT_MAP = new IdentMap();
	private static final IdentMap FIXED_FRAG_MAP = new IdentMap();
	static {
		for (Map.Entry<String, Repl> e : GBUFFERS_ENTITY_FRAG_MAP.map.entrySet()) {
			GBUFFERS_ENTITY_VERT_MAP.put(e.getKey(), e.getValue().text, e.getValue().decl);
		}
		GBUFFERS_ENTITY_VERT_MAP
			.put("gl_Vertex", "vec4(iris_Position + iris_DynModelOffset, 1.0)")
			.put("gl_MultiTexCoord1", "vec4(vec2(iris_UV2i), 0.0, 1.0)")
			.put("gl_MultiTexCoord2", "vec4(vec2(iris_UV2i), 0.0, 1.0)");

		for (Map.Entry<String, Repl> e : GBUFFERS_TERRAIN_FRAG_MAP.map.entrySet()) {
			GBUFFERS_TERRAIN_VERT_MAP.put(e.getKey(), e.getValue().text, e.getValue().decl);
		}
		GBUFFERS_TERRAIN_VERT_MAP
			.put("gl_Vertex", "vec4(iris_Position + iris_chunkOffset(), 1.0)")
			.put("gl_MultiTexCoord1", "vec4(vec2(iris_UV2i & 255), 0.0, 1.0)")
			.put("gl_MultiTexCoord2", "vec4(vec2(iris_UV2i & 255), 0.0, 1.0)")
			.put("gl_Normal", "iris_faceNormal()");

		IdentMap commonFixed = new IdentMap()
			.put("gl_ModelViewProjectionMatrixInverseTranspose",
				"transpose(iris_ModelViewMatrixInverse * iris_ProjectionMatrixInverse)",
				"uniform mat4 iris_ModelViewMatrixInverse;\nuniform mat4 iris_ProjectionMatrixInverse;\n")
			.put("gl_ModelViewProjectionMatrixInverse",
				"(iris_ModelViewMatrixInverse * iris_ProjectionMatrixInverse)",
				"uniform mat4 iris_ModelViewMatrixInverse;\nuniform mat4 iris_ProjectionMatrixInverse;\n")
			.put("gl_ModelViewProjectionMatrixTranspose",
				"transpose(iris_ProjectionMatrix * iris_ModelViewMatrix)",
				"uniform mat4 iris_ProjectionMatrix;\nuniform mat4 iris_ModelViewMatrix;\n")
			.put("gl_ModelViewProjectionMatrix",
				"(iris_ProjectionMatrix * iris_ModelViewMatrix)",
				"uniform mat4 iris_ProjectionMatrix;\nuniform mat4 iris_ModelViewMatrix;\n")
			.put("gl_ModelViewMatrixInverseTranspose",
				"transpose(iris_ModelViewMatrixInverse)", "uniform mat4 iris_ModelViewMatrixInverse;\n")
			.put("gl_ProjectionMatrixInverseTranspose",
				"transpose(iris_ProjectionMatrixInverse)", "uniform mat4 iris_ProjectionMatrixInverse;\n")
			.put("gl_ModelViewMatrixInverse",
				"iris_ModelViewMatrixInverse", "uniform mat4 iris_ModelViewMatrixInverse;\n")
			.put("gl_ProjectionMatrixInverse",
				"iris_ProjectionMatrixInverse", "uniform mat4 iris_ProjectionMatrixInverse;\n")
			.put("gl_ModelViewMatrixTranspose",
				"transpose(iris_ModelViewMatrix)", "uniform mat4 iris_ModelViewMatrix;\n")
			.put("gl_ProjectionMatrixTranspose",
				"transpose(iris_ProjectionMatrix)", "uniform mat4 iris_ProjectionMatrix;\n")
			.put("gl_ModelViewMatrix", "iris_ModelViewMatrix", "uniform mat4 iris_ModelViewMatrix;\n")
			.put("gl_ProjectionMatrix", "iris_ProjectionMatrix", "uniform mat4 iris_ProjectionMatrix;\n")
			.put("gl_NormalMatrix", "iris_NormalMatrix", "uniform mat3 iris_NormalMatrix;\n");

		for (Map.Entry<String, Repl> e : commonFixed.map.entrySet()) {
			FIXED_VERT_MAP.put(e.getKey(), e.getValue().text, e.getValue().decl);
			FIXED_FRAG_MAP.put(e.getKey(), e.getValue().text, e.getValue().decl);
		}
		FIXED_VERT_MAP
			.put("gl_Vertex", "vec4(iris_Position, 1.0)", "in vec3 iris_Position;\n")
			.put("gl_Color", "iris_Color", "in vec4 iris_Color;\n")
			.put("gl_Normal", "iris_Normal", "in vec3 iris_Normal;\n")
			.put("gl_MultiTexCoord0", "vec4(iris_UV0, 0.0, 1.0)", "in vec2 iris_UV0;\n")
			.put("gl_MultiTexCoord1", "vec4(iris_UV2, 0.0, 1.0)", "in vec2 iris_UV2;\n")
			.put("gl_MultiTexCoord2", "vec4(iris_UV2, 0.0, 1.0)", "in vec2 iris_UV2;\n")
			.put("gl_MultiTexCoord3", "vec4(0.0, 0.0, 0.0, 1.0)")
			.put("gl_FrontColor", "iris_FrontColor", "out vec4 iris_FrontColor;\n")
			.put("gl_FogFragCoord", "iris_FogFragCoord", "out float iris_FogFragCoord;\n");
		FIXED_FRAG_MAP
			.put("gl_Color", "iris_FrontColor", "in vec4 iris_FrontColor;\n")
			.put("gl_FogFragCoord", "iris_FogFragCoord", "in float iris_FogFragCoord;\n");
	}

	public static Output translate(final String code, final boolean vertex, final int version) {
		return translate(code, vertex, version, false);
	}

	public static Output translate(final String code, final boolean vertex, final int version, final boolean gbuffers) {
		return translate(code, vertex, version, gbuffers, true);
	}

	public static Output translate(final String code, final boolean vertex, final int version, final boolean gbuffers, final boolean flipZ) {
		return translate(code, vertex, version, gbuffers, flipZ, false);
	}

	public static Output translate(final String code, final boolean vertex, final int version, final boolean gbuffers,
		final boolean flipZ, final boolean entity) {
		return translate(code, vertex, version, gbuffers, flipZ, entity, false);
	}

	public static Output translate(final String code, final boolean vertex, final int version, final boolean gbuffers,
		final boolean flipZ, final boolean entity, final boolean multiDraw) {
		return translate(code, vertex, version, gbuffers, flipZ, entity, multiDraw, false, false);
	}

	public static Output translate(final String code, final boolean vertex, final int version, final boolean gbuffers,
		final boolean flipZ, final boolean entity, final boolean multiDraw,
		final boolean webgpuMode, final boolean webgpuInstancedTerrain) {
		Output out = new Output();
		String s = code;

		s = stripImages(s, out);
		s = stripDesktopLayouts(s);
		s = convertDoubleTypes(s);
		s = renameIdentifiers(s, version, out);
		s = qualifiers(s, vertex, version);
		s = flattenInterfaceBlocks(s);
		s = convertArraysAndBraces(s);
		s = autoFlatIntVaryings(s, vertex);
		s = textureFunctions(s, version);

		StringBuilder decls = new StringBuilder();
		s = rewriteCoreProfileUniforms(s, vertex, gbuffers, entity, decls);

		boolean useWebgpuInstanced = webgpuMode && webgpuInstancedTerrain && gbuffers && vertex && !entity;
		boolean useMultiDraw = !webgpuMode && multiDraw && terrainMultiDraw && gbuffers && vertex && !entity;
		boolean wrapFragDepth = false;
		if (gbuffers) {
			if (vertex) {
				if (entity) {
					ensureDecl(decls, webgpuMode ? ENTITY_VERTEX_DECLS_WEBGPU : ENTITY_VERTEX_DECLS);
				} else {
					if (useWebgpuInstanced) {
						ensureDecl(decls, GBUFFERS_VERTEX_DECLS_WEBGPU_INSTANCED);
					} else if (webgpuMode) {
						ensureDecl(decls, GBUFFERS_VERTEX_DECLS_WEBGPU_SEPARATE);
					} else {
						ensureDecl(decls, useMultiDraw ? GBUFFERS_VERTEX_DECLS_MULTIDRAW : GBUFFERS_VERTEX_DECLS);
					}
					ensureDecl(decls, BLOCK_TAG_DECLS);
					if (useMultiDraw && s.contains("iris_ChunkVisibility")) {
						s = replaceIdent(s, "iris_ChunkVisibility", "intBitsToFloat(web263Rows[gl_DrawID].w)");
					}
				}
			} else if (flipZ) {
				if (containsIdent(s, "gl_FragCoord")) {
					s = replaceIdent(s, "gl_FragCoord", "iris_fragCoord()");
					decls.append("vec4 iris_fragCoord() { return vec4(gl_FragCoord.xy, 1.0 - gl_FragCoord.z, gl_FragCoord.w); }\n");
				}
				if (containsIdent(s, "gl_FragDepth")) {
					s = replaceIdent(s, "gl_FragDepth", "iris_FragDepth");
					decls.append("float iris_FragDepth;\n");
					decls.append("float iris_fragCoordZ() { return 1.0 - gl_FragCoord.z; }\n");
					wrapFragDepth = true;
				}
			}
			if (entity) {
				if (s.contains("gl_") || s.contains("iris_ColorModulator")) {
					s = replaceIdentMap(s, vertex ? GBUFFERS_ENTITY_VERT_MAP : GBUFFERS_ENTITY_FRAG_MAP, decls, false);
				}
				if (vertex && s.contains("ftransform")) {
					s = FTRANSFORM.matcher(s).replaceAll(
						"(iris_gbProjection * iris_entityModelView() * vec4(iris_Position + iris_DynModelOffset, 1.0))");
					ensureDecl(decls, ENTITY_MODEL_VIEW_DECL + "uniform mat4 iris_gbProjection;\n");
				}
			} else {
				if (s.contains("gl_")) {
					s = replaceIdentMap(s, vertex ? GBUFFERS_TERRAIN_VERT_MAP : GBUFFERS_TERRAIN_FRAG_MAP, decls, false);
				}
				if (vertex && s.contains("ftransform")) {
					s = FTRANSFORM.matcher(s).replaceAll("(iris_gbModelViewProjection * vec4(iris_Position + iris_chunkOffset(), 1.0))");
					ensureDecl(decls, "uniform mat4 iris_gbModelViewProjection;\n");
				}
			}
		}

		if (vertex) {
			s = rewriteVertexInputs(s, gbuffers, entity, decls, out);
		}
		s = fixedFunction(s, vertex, gbuffers, entity, decls);
		if (webgpuMode && vertex && !gbuffers) {
			assignPostVertexLocations(decls);
		}
		StringBuilder fragInit = new StringBuilder();
		if (!vertex) {
			s = fragmentOutputs(s, out, decls, fragInit);
		}
		s = stripUniformInitializers(s);
		// Move global initializers into the pack's own main() BEFORE wrapping main() into iris_pack_main(),
		// so moved initializers always run AFTER mc_Entity / at_tangent / va* / iris_FragDepth setup.
		s = moveGlobalInitializers(s, out);
		if (fragInit.length() > 0) {
			s = prependIntoMain(s, fragInit.toString());
		}

		if (vertex && (gbuffers && flipZ || !out.vertexInit.isEmpty())) {
			Matcher main = MAIN_DECL.matcher(s);
			if (main.find()) {
				s = s.substring(0, main.start()) + "void iris_pack_main() {" + s.substring(main.end())
					+ "\nvoid main() { " + out.vertexInit + "iris_pack_main();"
					+ (gbuffers && flipZ ? " gl_Position.z = -gl_Position.z;" : "") + " }\n";
			}
		} else if (wrapFragDepth) {
			Matcher main = MAIN_DECL.matcher(s);
			if (main.find()) {
				s = s.substring(0, main.start()) + "void iris_pack_main() {" + s.substring(main.end())
					+ "\nvoid main() { iris_FragDepth = iris_fragCoordZ(); iris_pack_main(); gl_FragDepth = 1.0 - iris_FragDepth; }\n";
			}
		}

		String polyfills = polyfills(s);
		if (upfrontIntCoercion) {
			s = coerceIntFloat(s, decls.toString(), polyfills);
		}
		out.source = (useMultiDraw ? HEADER_PREFIX_MULTIDRAW : HEADER_PREFIX) + decls + polyfills + s;
		return out;
	}

	private static void ensureDecl(final StringBuilder decls, final String decl) {
		for (String line : decl.split("\n")) {
			if (!line.isEmpty() && decls.indexOf(line) < 0) {
				decls.append(line).append('\n');
			}
		}
	}

	private static String prependIntoMain(final String s, final String code) {
		Matcher m = WRAPPER_MAIN_DECL.matcher(s);
		if (!m.find()) {
			m = MAIN_DECL.matcher(s);
			if (!m.find()) {
				return s;
			}
		}
		return s.substring(0, m.end()) + "\n" + code + s.substring(m.end());
	}

	/** Strips desktop-only layout qualifiers and empty/builtin redeclarations left behind. */
	static String stripDesktopLayouts(String s) {
		if (!s.contains("layout")) {
			return s;
		}
		Matcher m = LAYOUT_BLOCK.matcher(s);
		StringBuilder out = new StringBuilder(s.length());
		int from = 0;
		while (m.find()) {
			String inner = m.group(1);
			String cleaned = DESKTOP_LAYOUT_QUAL.matcher(inner).replaceAll("");
			// Rebuild remaining comma-separated qualifiers
			StringBuilder kept = new StringBuilder();
			for (String part : cleaned.split(",")) {
				String t = part.trim();
				if (!t.isEmpty()) {
					if (kept.length() > 0) {
						kept.append(", ");
					}
					kept.append(t);
				}
			}
			out.append(s, from, m.start());
			if (kept.length() > 0) {
				out.append("layout(").append(kept).append(')');
			}
			from = m.end();
		}
		out.append(s, from, s.length());
		return EMPTY_IN_OUT_STMT.matcher(out.toString()).replaceAll("");
	}

	/** Lowers GLSL 4.00 double/dvecN/dmatN types and lf literals to float/vecN/matN. */
	static String convertDoubleTypes(String s) {
		if (s.contains("lf") || s.contains("LF") || s.contains("lF") || s.contains("Lf")) {
			s = DOUBLE_LITERAL_SUFFIX.matcher(s).replaceAll("$1");
		}
		if (!s.contains("double") && !s.contains("dvec") && !s.contains("dmat")) {
			return s;
		}
		boolean doubleIsVar = s.contains("double") && DOUBLE_VAR_DECL.matcher(s).find();
		Matcher m = DOUBLE_TYPE_USE.matcher(s);
		StringBuilder out = new StringBuilder(s.length());
		int from = 0;
		while (m.find()) {
			String tok = m.group(1);
			String repl;
			if (tok.equals("double")) {
				repl = doubleIsVar ? "double_" : "float";
			} else {
				repl = tok.substring(1); // dvec3 -> vec3, dmat4x3 -> mat4x3
			}
			out.append(s, from, m.start()).append(repl);
			from = m.end();
		}
		return out.append(s, from, s.length()).toString();
	}

	/** Flattens desktop in/out interface blocks and drops gl_PerVertex redeclarations. */
	static String flattenInterfaceBlocks(final String s) {
		if (!s.contains("{")) {
			return s;
		}
		Matcher m = INTERFACE_BLOCK.matcher(s);
		if (!m.find()) {
			return s;
		}
		// Only replace global-scope interface blocks (not inside functions)
		List<int[]> spans = new ArrayList<>();
		List<String> replacements = new ArrayList<>();
		Map<String, String> memberRenames = new LinkedHashMap<>();
		m.reset();
		while (m.find()) {
			if (braceDepthAt(s, m.start()) != 0) {
				continue;
			}
			String blockQuals = m.group(1) == null ? "" : m.group(1);
			String dir = m.group(2);
			String blockName = m.group(3);
			String body = m.group(4);
			String inst = m.group(5);
			spans.add(new int[] {m.start(), m.end()});
			if (blockName.equals("gl_PerVertex")) {
				replacements.add("");
				continue;
			}
			StringBuilder flat = new StringBuilder();
			for (String rawStmt : body.split(";")) {
				String stmt = rawStmt.trim();
				if (stmt.isEmpty()) {
					continue;
				}
				Matcher mm = MEMBER_DECL.matcher(stmt + ";");
				if (!mm.matches()) {
					continue;
				}
				String mQuals = mm.group(1) == null ? "" : mm.group(1);
				String mType = mm.group(2);
				for (String item : splitTopLevel(mm.group(3), ',')) {
					String decl = item.trim();
					int br = decl.indexOf('[');
					String memberName = (br >= 0 ? decl.substring(0, br) : decl).trim();
					String arr = br >= 0 ? decl.substring(br) : "";
					if (memberName.isEmpty()) {
						continue;
					}
					String outName = inst != null ? "iris_blk_" + blockName + "_" + memberName : memberName;
					String combinedQuals = mergeQuals(blockQuals, mQuals);
					flat.append(combinedQuals).append(dir).append(' ').append(mType).append(' ').append(outName).append(arr).append(";\n");
					if (inst != null) {
						memberRenames.put(inst + "." + memberName, outName);
					}
				}
			}
			replacements.add(flat.toString());
		}
		if (spans.isEmpty()) {
			return s;
		}
		StringBuilder rebuilt = new StringBuilder(s.length());
		int from = 0;
		for (int i = 0; i < spans.size(); i++) {
			rebuilt.append(s, from, spans.get(i)[0]).append(replacements.get(i));
			from = spans.get(i)[1];
		}
		rebuilt.append(s, from, s.length());
		String res = rebuilt.toString();
		for (Map.Entry<String, String> e : memberRenames.entrySet()) {
			int dot = e.getKey().indexOf('.');
			String inst = e.getKey().substring(0, dot);
			String mem = e.getKey().substring(dot + 1);
			res = Pattern.compile("\\b" + Pattern.quote(inst) + "\\s*\\.\\s*" + Pattern.quote(mem) + "\\b")
				.matcher(res).replaceAll(e.getValue());
		}
		return res;
	}

	private static String mergeQuals(final String a, final String b) {
		if (a.isEmpty()) {
			return b;
		}
		if (b.isEmpty()) {
			return a;
		}
		StringBuilder out = new StringBuilder(a);
		for (String q : b.trim().split("\\s+")) {
			if (!q.isEmpty() && !a.contains(q)) {
				out.append(q).append(' ');
			}
		}
		return out.toString();
	}

	private static int braceDepthAt(final String s, final int pos) {
		int depth = 0;
		for (int i = 0; i < pos; i++) {
			char c = s.charAt(i);
			if (c == '{') {
				depth++;
			} else if (c == '}') {
				depth--;
			}
		}
		return depth;
	}

	/** Converts C-style `{ ... }` aggregate initializers and unsized `type[]` arrays to ES 3.00 syntax. */
	static String convertArraysAndBraces(String s) {
		// 1. C-style `{ ... }` initializers on declarations: `const float a[] = { 1.0, 2.0 };`
		if (s.contains("= {") || s.contains("={") || s.contains("=\n{") || s.contains("=\t{")) {
			Matcher m = BRACE_INIT_DECL.matcher(s);
			StringBuilder out = new StringBuilder(s.length() + 32);
			int from = 0;
			while (m.find(from)) {
				int openBrace = m.end() - 1;
				int closeBrace = matchBrace(s, openBrace);
				if (closeBrace < 0) {
					break;
				}
				String quals = m.group(1) == null ? "" : m.group(1);
				String type = m.group(2);
				String sizeBefore = m.group(3);
				String name = m.group(4);
				String sizeAfter = m.group(5);
				String body = s.substring(openBrace + 1, closeBrace);
				List<String> items = splitNonEmptyTopLevel(body, ',');
				StringBuilder convertedItems = new StringBuilder();
				for (int i = 0; i < items.size(); i++) {
					if (i > 0) {
						convertedItems.append(", ");
					}
					String it = items.get(i).trim();
					if (it.startsWith("{") && it.endsWith("}")) {
						convertedItems.append(type).append('(').append(it, 1, it.length() - 1).append(')');
					} else {
						convertedItems.append(it);
					}
				}
				String explicitSize = sizeBefore != null && !sizeBefore.trim().isEmpty() ? sizeBefore.trim()
					: sizeAfter != null && !sizeAfter.trim().isEmpty() ? sizeAfter.trim()
					: Integer.toString(items.size());
				boolean isArray = sizeBefore != null || sizeAfter != null;
				out.append(s, from, m.start()).append(quals).append(type).append(' ').append(name);
				if (isArray) {
					out.append('[').append(explicitSize).append("] = ")
						.append(type).append('[').append(explicitSize).append("](").append(convertedItems).append(')');
				} else {
					out.append(" = ").append(type).append('(').append(convertedItems).append(')');
				}
				from = closeBrace + 1;
			}
			out.append(s, from, s.length());
			s = out.toString();
		}
		// 2. Unsized array constructors `type[](a, b, c)` -> `type[3](a, b, c)`
		if (s.contains("[]")) {
			Matcher m = UNSIZED_CTOR.matcher(s);
			StringBuilder out = new StringBuilder(s.length() + 16);
			int from = 0;
			while (m.find(from)) {
				int open = m.end() - 1;
				int close = matchParen(s, open);
				if (close < 0) {
					break;
				}
				String type = m.group(1);
				String inner = s.substring(open + 1, close);
				int count = splitNonEmptyTopLevel(inner, ',').size();
				out.append(s, from, m.start()).append(type).append('[').append(count).append("](").append(inner).append(')');
				from = close + 1;
			}
			out.append(s, from, s.length());
			s = out.toString();
			// 3. Unsized array declarations initialized from sized constructors
			s = UNSIZED_DECL_AFTER.matcher(s).replaceAll("$1$2 $3[$4] = $2[$4]");
			s = UNSIZED_DECL_BEFORE.matcher(s).replaceAll("$1$2 $3[$4] = $2[$4]");
		}
		return s;
	}

	private static int matchBrace(final String s, final int open) {
		int level = 0;
		for (int i = open; i < s.length(); i++) {
			char c = s.charAt(i);
			if (c == '{') {
				level++;
			} else if (c == '}') {
				if (--level == 0) {
					return i;
				}
			}
		}
		return -1;
	}

	private static List<String> splitNonEmptyTopLevel(final String s, final char sep) {
		List<String> out = new ArrayList<>();
		for (String p : splitTopLevel(s, sep)) {
			if (!p.trim().isEmpty()) {
				out.add(p);
			}
		}
		return out;
	}

	/** Adds `flat` to global-scope integer varyings (vertex `out`, fragment `in`) as ES 3.00 requires. */
	static String autoFlatIntVaryings(final String s, final boolean vertex) {
		String targetDir = vertex ? "out" : "in";
		StringBuilder out = new StringBuilder(s.length() + 32);
		int depth = 0;
		int parens = 0;
		int stmtStart = 0;
		int n = s.length();
		for (int i = 0; i < n; i++) {
			char c = s.charAt(i);
			if (c == '(') {
				parens++;
			} else if (c == ')') {
				parens--;
			} else if (c == '{') {
				if (depth == 0) {
					out.append(s, stmtStart, i + 1);
					stmtStart = i + 1;
				}
				depth++;
			} else if (c == '}') {
				depth--;
				if (depth == 0) {
					out.append(s, stmtStart, i + 1);
					stmtStart = i + 1;
				}
			} else if (c == ';' && depth == 0 && parens == 0) {
				String stmt = s.substring(stmtStart, i + 1);
				String trimmed = stmt.trim();
				Matcher m = STAGE_VARYING_STMT.matcher(trimmed);
				if (m.matches() && m.group(3).equals(targetDir) && isIntVaryingType(m.group(4))
					&& !m.group(2).contains("flat")) {
					String layout = m.group(1) == null ? "" : m.group(1);
					String rest = trimmed.substring(layout.length());
					int lead = stmt.indexOf(trimmed);
					out.append(stmt, 0, Math.max(0, lead)).append(layout).append("flat ").append(rest);
				} else {
					out.append(stmt);
				}
				stmtStart = i + 1;
			}
		}
		return out.append(s, stmtStart, n).toString();
	}

	private static boolean isIntVaryingType(final String type) {
		return type.equals("int") || type.equals("uint") || type.startsWith("ivec") || type.startsWith("uvec");
	}

	/**
	 * Maps Iris 1.17+ Core Profile uniforms (both explicitly declared as {@code uniform} and
	 * implicitly referenced without a declaration, as Iris injects in {@code gbuffers_line.vsh}
	 * and other core-profile shaders) to {@code iris_*} uniforms/helpers.
	 */
	private static String rewriteCoreProfileUniforms(String s, final boolean vertex, final boolean gbuffers,
		final boolean entity, final StringBuilder decls) {
		Matcher m = CORE_UNIFORM_DECL.matcher(s);
		Map<String, String> found = new LinkedHashMap<>();
		StringBuilder stripped = null;
		int from = 0;
		while (m.find()) {
			String type = m.group(1);
			String declList = m.group(2);
			List<String> items = splitTopLevel(declList, ',');
			List<String> kept = null;
			boolean matchedAny = false;
			for (int k = 0; k < items.size(); k++) {
				String raw = items.get(k).trim();
				if (raw.isEmpty()) {
					continue;
				}
				int eq = topLevelIndexOf(raw, '=');
				String declName = (eq >= 0 ? raw.substring(0, eq) : raw).trim();
				if (CORE_UNIFORM_NAMES.contains(declName)) {
					found.put(declName, type);
					matchedAny = true;
				} else {
					if (kept == null) {
						kept = new ArrayList<>();
					}
					kept.add(raw);
				}
			}
			if (matchedAny) {
				if (stripped == null) {
					stripped = new StringBuilder(s.length());
				}
				stripped.append(s, from, m.start());
				if (kept != null && !kept.isEmpty()) {
					stripped.append("uniform ").append(type).append(' ').append(String.join(", ", kept)).append(';');
				}
				from = m.end();
			}
		}
		if (stripped != null) {
			s = stripped.append(s, from, s.length()).toString();
		}
		// Also recognize Iris core-profile uniforms referenced without an explicit `uniform` declaration
		// (e.g. gbuffers_line.vsh using projectionMatrix / modelViewMatrix directly), skipping any name
		// declared as a local variable, parameter, struct field, or function.
		for (String name : AUTO_CORE_UNIFORMS) {
			if (!found.containsKey(name) && containsBareIdent(s, name) && !isDeclaredIdent(s, name)) {
				found.put(name, "");
			}
		}
		if (found.isEmpty()) {
			return s;
		}
		for (String name : found.keySet()) {
			switch (name) {
				case "chunkOffset":
					if (gbuffers && vertex && !entity) {
						s = replaceBareIdent(s, "chunkOffset", "iris_chunkOffset()");
					} else {
						s = replaceBareIdent(s, "chunkOffset", "vec3(0.0)");
					}
					break;
				case "modelViewMatrix":
					if (gbuffers && entity) {
						s = replaceBareIfPresent(s, "modelViewMatrix", "iris_entityModelView()", decls, ENTITY_MODEL_VIEW_DECL);
					} else if (gbuffers) {
						s = replaceBareIfPresent(s, "modelViewMatrix", "iris_gbModelView", decls, "uniform mat4 iris_gbModelView;\n");
					} else {
						s = replaceBareIfPresent(s, "modelViewMatrix", "iris_ModelViewMatrix", decls, "uniform mat4 iris_ModelViewMatrix;\n");
					}
					break;
				case "modelViewMatrixInverse":
					if (gbuffers && entity) {
						s = replaceBareIfPresent(s, "modelViewMatrixInverse", "inverse(iris_entityModelView())", decls, ENTITY_MODEL_VIEW_DECL);
					} else if (gbuffers) {
						s = replaceBareIfPresent(s, "modelViewMatrixInverse", "iris_gbModelViewInverse", decls, "uniform mat4 iris_gbModelViewInverse;\n");
					} else {
						s = replaceBareIfPresent(s, "modelViewMatrixInverse", "iris_ModelViewMatrixInverse", decls, "uniform mat4 iris_ModelViewMatrixInverse;\n");
					}
					break;
				case "projectionMatrix":
					if (gbuffers) {
						s = replaceBareIfPresent(s, "projectionMatrix", "iris_gbProjection", decls, "uniform mat4 iris_gbProjection;\n");
					} else {
						s = replaceBareIfPresent(s, "projectionMatrix", "iris_ProjectionMatrix", decls, "uniform mat4 iris_ProjectionMatrix;\n");
					}
					break;
				case "projectionMatrixInverse":
					if (gbuffers) {
						s = replaceBareIfPresent(s, "projectionMatrixInverse", "iris_gbProjectionInverse", decls, "uniform mat4 iris_gbProjectionInverse;\n");
					} else {
						s = replaceBareIfPresent(s, "projectionMatrixInverse", "iris_ProjectionMatrixInverse", decls, "uniform mat4 iris_ProjectionMatrixInverse;\n");
					}
					break;
				case "modelViewProjectionMatrix":
					if (gbuffers && entity) {
						s = replaceBareIfPresent(s, "modelViewProjectionMatrix", "(iris_gbProjection * iris_entityModelView())",
							decls, ENTITY_MODEL_VIEW_DECL + "uniform mat4 iris_gbProjection;\n");
					} else if (gbuffers) {
						s = replaceBareIfPresent(s, "modelViewProjectionMatrix", "iris_gbModelViewProjection", decls, "uniform mat4 iris_gbModelViewProjection;\n");
					} else {
						s = replaceBareIfPresent(s, "modelViewProjectionMatrix", "(iris_ProjectionMatrix * iris_ModelViewMatrix)",
							decls, "uniform mat4 iris_ProjectionMatrix;\nuniform mat4 iris_ModelViewMatrix;\n");
					}
					break;
				case "normalMatrix":
					if (gbuffers && entity) {
						s = replaceBareIfPresent(s, "normalMatrix", "iris_dynNormalMatrix()", decls, ENTITY_MODEL_VIEW_DECL + DYN_NORMAL_MATRIX_FN);
					} else if (gbuffers) {
						s = replaceBareIfPresent(s, "normalMatrix", "iris_gbNormalMatrix", decls, "uniform mat3 iris_gbNormalMatrix;\n");
					} else {
						s = replaceBareIfPresent(s, "normalMatrix", "iris_NormalMatrix", decls, "uniform mat3 iris_NormalMatrix;\n");
					}
					break;
				case "textureMatrix":
					if (gbuffers && entity) {
						s = replaceBareIfPresent(s, "textureMatrix", "iris_DynTextureMat", decls, DYNAMIC_TRANSFORMS_UBO);
					} else {
						s = replaceBareIfPresent(s, "textureMatrix", "iris_TextureMatrix0", decls, "uniform mat4 iris_TextureMatrix0;\n");
					}
					break;
				case "colorModulator":
					if (gbuffers && entity) {
						s = replaceBareIfPresent(s, "colorModulator", "iris_DynColorModulator", decls, DYNAMIC_TRANSFORMS_UBO);
					} else {
						s = replaceBareIfPresent(s, "colorModulator", "iris_ColorModulator", decls, "uniform vec4 iris_ColorModulator;\n");
					}
					break;
				case "iris_ColorModulator":
					if (gbuffers && entity) {
						s = replaceBareIfPresent(s, "iris_ColorModulator", "iris_DynColorModulator", decls, DYNAMIC_TRANSFORMS_UBO);
					} else {
						ensureDecl(decls, "uniform vec4 iris_ColorModulator;\n");
					}
					break;
				default:
					break;
			}
		}
		return s;
	}

	/**
	 * Rewrites all pack-declared vertex {@code in} attributes (supporting {@code layout(...)},
	 * precision qualifiers, and comma-separated lists): known Iris core/OptiFine attributes
	 * ({@code vaPosition}, {@code vaColor}, {@code vaUV0}, {@code vaUV1}, {@code vaUV2},
	 * {@code vaNormal}, {@code mc_Entity}, {@code at_tangent}, {@code mc_midTexCoord},
	 * {@code at_midBlock}, {@code at_velocity}) become globals initialized in {@link Output#vertexInit},
	 * and any unknown unbound {@code in} is synthesized as a zero-initialized global so it can
	 * NEVER collide with VAO attribute locations 0..3. Also synthesizes undeclared Iris core-profile
	 * attributes ({@code vaPosition}, {@code vaColor}, {@code vaUV0}, {@code vaUV2}, {@code vaNormal})
	 * when referenced without an explicit {@code in} declaration.
	 */
	private static String rewriteVertexInputs(final String s, final boolean gbuffers, final boolean entity,
		final StringBuilder decls, final Output out) {
		StringBuilder init = new StringBuilder(out.vertexInit);
		StringBuilder rebuilt = new StringBuilder(s.length() + 64);
		Set<String> declaredIns = new HashSet<>();
		int depth = 0;
		int parens = 0;
		int stmtStart = 0;
		int n = s.length();
		for (int i = 0; i < n; i++) {
			char c = s.charAt(i);
			if (c == '(') {
				parens++;
			} else if (c == ')') {
				parens--;
			} else if (c == '{') {
				if (depth == 0) {
					rebuilt.append(s, stmtStart, i + 1);
					stmtStart = i + 1;
				}
				depth++;
			} else if (c == '}') {
				depth--;
				if (depth == 0) {
					rebuilt.append(s, stmtStart, i + 1);
					stmtStart = i + 1;
				}
			} else if (c == ';' && depth == 0 && parens == 0) {
				String stmt = s.substring(stmtStart, i + 1);
				String trimmed = stmt.trim();
				Matcher m = STAGE_VARYING_STMT.matcher(trimmed);
				if (m.matches() && m.group(3).equals("in")) {
					String type = m.group(4);
					String declList = m.group(5);
					int lead = stmt.indexOf(trimmed);
					String indent = lead > 0 ? stmt.substring(0, lead) : "";
					StringBuilder replacement = new StringBuilder();
					for (String item : splitTopLevel(declList, ',')) {
						String decl = item.trim();
						if (decl.isEmpty()) {
							continue;
						}
						int eq = decl.indexOf('=');
						if (eq >= 0) {
							decl = decl.substring(0, eq).trim();
						}
						int br = decl.indexOf('[');
						String name = (br >= 0 ? decl.substring(0, br) : decl).trim();
						String arr = br >= 0 ? decl.substring(br) : "";
						declaredIns.add(name);
						if (name.startsWith("iris_")) {
							if (!arr.isEmpty() || decls.indexOf("in " + type + " " + name + ";") < 0) {
								replacement.append(indent).append("in ").append(type).append(' ').append(name).append(arr).append(";\n");
							}
							continue;
						}
						String initExpr = arr.isEmpty() ? vertexAttrInitExpr(name, type, gbuffers, entity, decls) : null;
						if (initExpr != null) {
							replacement.append(indent).append(type).append(' ').append(name).append(";\n");
							init.append(name).append(" = ").append(initExpr).append("; ");
						} else if (arr.isEmpty()) {
							replacement.append(indent).append(type).append(' ').append(name).append(" = ").append(zeroInit(type)).append(";\n");
						} else {
							replacement.append(indent).append(type).append(' ').append(name).append(arr).append(";\n");
						}
					}
					rebuilt.append(replacement);
				} else {
					rebuilt.append(stmt);
				}
				stmtStart = i + 1;
			}
		}
		rebuilt.append(s, stmtStart, n);
		String result = rebuilt.toString();
		// Synthesize Iris core-profile vertex attributes used without explicit `in` declaration
		for (String[] pair : AUTO_CORE_VERTEX_ATTRS) {
			String name = pair[0];
			String type = pair[1];
			if (!declaredIns.contains(name) && containsBareIdent(result, name) && !isDeclaredIdent(result, name)) {
				String initExpr = vertexAttrInitExpr(name, type, gbuffers, entity, decls);
				if (initExpr != null) {
					ensureDecl(decls, type + " " + name + ";\n");
					init.append(name).append(" = ").append(initExpr).append("; ");
				}
			}
		}
		out.vertexInit = init.toString();
		return result;
	}

	/** Adds canonical WebGPU {@code layout(location = N)} qualifiers to emitted post-processing vertex inputs. */
	private static void assignPostVertexLocations(final StringBuilder decls) {
		replaceDeclLine(decls, "in vec3 iris_Position;", "layout(location = 0) in vec3 iris_Position;");
		replaceDeclLine(decls, "in vec2 iris_UV0;", "layout(location = 1) in vec2 iris_UV0;");
		replaceDeclLine(decls, "in vec4 iris_Color;", "layout(location = 2) in vec4 iris_Color;");
		replaceDeclLine(decls, "in vec3 iris_Normal;", "layout(location = 3) in vec3 iris_Normal;");
		replaceDeclLine(decls, "in vec2 iris_UV2;", "layout(location = 4) in vec2 iris_UV2;");
	}

	private static void replaceDeclLine(final StringBuilder decls, final String bare, final String located) {
		int idx = decls.indexOf(bare);
		if (idx < 0) {
			return;
		}
		if (idx > 0 && decls.charAt(idx - 1) != '\n') {
			return; // already qualified (e.g. layout(...))
		}
		decls.replace(idx, idx + bare.length(), located);
	}

	private static String vertexAttrInitExpr(final String name, final String type, final boolean gbuffers,
		final boolean entity, final StringBuilder decls) {
		switch (name) {
			case "vaPosition":
				ensureDecl(decls, "in vec3 iris_Position;\n");
				if (gbuffers && entity) {
					ensureDecl(decls, DYNAMIC_TRANSFORMS_UBO);
					return convertVec3(type, "(iris_Position + iris_DynModelOffset)", "1.0");
				}
				return convertVec3(type, "iris_Position", "1.0");
			case "vaColor":
				ensureDecl(decls, "in vec4 iris_Color;\n");
				return convertVec4(type, "iris_Color");
			case "vaUV0":
				ensureDecl(decls, "in vec2 iris_UV0;\n");
				return convertVec2(type, "iris_UV0");
			case "vaUV1":
				return convertIvec2(type, "ivec2(0, 10)");
			case "vaUV2":
				if (gbuffers) {
					ensureDecl(decls, "in ivec2 iris_UV2i;\n");
					return convertIvec2(type, entity ? "iris_UV2i" : "(iris_UV2i & 255)");
				}
				ensureDecl(decls, "in vec2 iris_UV2;\n");
				return convertVec2(type, "iris_UV2");
			case "vaNormal":
				if (gbuffers && !entity) {
					return convertVec3(type, "iris_faceNormal()", "0.0");
				}
				ensureDecl(decls, "in vec3 iris_Normal;\n");
				return convertVec3(type, "iris_Normal", "0.0");
			case "mc_Entity":
				if (gbuffers && !entity) {
					return convertScalarId(type, "iris_blockId()");
				}
				return convertScalarId(type, "-1.0");
			case "at_tangent":
				if (gbuffers) {
					return convertVec4(type, entity ? "iris_entityTangent()" : "iris_tangent()");
				}
				return convertVec4(type, "vec4(1.0, 0.0, 0.0, 1.0)");
			case "mc_midTexCoord":
				ensureDecl(decls, "in vec2 iris_UV0;\n");
				return convertVec2(type, "iris_UV0");
			case "at_midBlock":
			case "at_velocity":
				return zeroInit(type);
			default:
				return null;
		}
	}

	private static String convertVec2(final String type, final String expr) {
		switch (type) {
			case "vec2": return expr;
			case "vec3": return "vec3(" + expr + ", 0.0)";
			case "vec4": return "vec4(" + expr + ", 0.0, 1.0)";
			case "float": return "(" + expr + ").x";
			case "ivec2": return "ivec2(" + expr + ")";
			case "ivec3": return "ivec3(ivec2(" + expr + "), 0)";
			case "ivec4": return "ivec4(ivec2(" + expr + "), 0, 1)";
			case "uvec2": return "uvec2(" + expr + ")";
			default: return type + "(" + expr + ")";
		}
	}

	private static String convertIvec2(final String type, final String expr) {
		switch (type) {
			case "ivec2": return expr;
			case "ivec3": return "ivec3(" + expr + ", 0)";
			case "ivec4": return "ivec4(" + expr + ", 0, 1)";
			case "uvec2": return "uvec2(" + expr + ")";
			case "vec2": return "vec2(" + expr + ")";
			case "vec3": return "vec3(vec2(" + expr + "), 0.0)";
			case "vec4": return "vec4(vec2(" + expr + "), 0.0, 1.0)";
			case "int": return "(" + expr + ").x";
			case "float": return "float((" + expr + ").x)";
			default: return type + "(" + expr + ")";
		}
	}

	private static String convertVec3(final String type, final String expr, final String w) {
		switch (type) {
			case "vec3": return expr;
			case "vec4": return "vec4(" + expr + ", " + w + ")";
			case "vec2": return "(" + expr + ").xy";
			case "float": return "(" + expr + ").x";
			case "ivec3": return "ivec3(" + expr + ")";
			case "ivec4": return "ivec4(ivec3(" + expr + "), " + (w.equals("1.0") ? "1" : "0") + ")";
			default: return type + "(" + expr + ")";
		}
	}

	private static String convertVec4(final String type, final String expr) {
		switch (type) {
			case "vec4": return expr;
			case "vec3": return "(" + expr + ").xyz";
			case "vec2": return "(" + expr + ").xy";
			case "float": return "(" + expr + ").x";
			case "ivec4": return "ivec4(" + expr + ")";
			default: return type + "(" + expr + ")";
		}
	}

	private static String convertScalarId(final String type, final String floatExpr) {
		switch (type) {
			case "float": return floatExpr;
			case "vec2": return "vec2(" + floatExpr + ", 0.0)";
			case "vec3": return "vec3(" + floatExpr + ", 0.0, 0.0)";
			case "vec4": return "vec4(" + floatExpr + ", 0.0, 0.0, 0.0)";
			case "int": return "int(" + floatExpr + ")";
			case "uint": return "uint(max(0.0, " + floatExpr + "))";
			case "ivec2": return "ivec2(int(" + floatExpr + "), 0)";
			case "ivec3": return "ivec3(int(" + floatExpr + "), 0, 0)";
			case "ivec4": return "ivec4(int(" + floatExpr + "), 0, 0, 0)";
			case "uvec2": return "uvec2(uint(max(0.0, " + floatExpr + ")), 0u)";
			case "uvec3": return "uvec3(uint(max(0.0, " + floatExpr + ")), 0u, 0u)";
			case "uvec4": return "uvec4(uint(max(0.0, " + floatExpr + ")), 0u, 0u, 0u)";
			default: return type + "(" + floatExpr + ")";
		}
	}

	private static String zeroInit(final String type) {
		if (type.equals("float") || type.startsWith("vec") || type.startsWith("mat")) {
			return type + "(0.0)";
		}
		if (type.equals("uint") || type.startsWith("uvec")) {
			return type + "(0u)";
		}
		if (type.equals("bool") || type.startsWith("bvec")) {
			return type + "(false)";
		}
		return type + "(0)";
	}

	/**
	 * Image load/store (voxelization in Solas and others) has no WebGL2 equivalent: image uniforms
	 * are dropped, stores become no-ops, loads read zero and sizes are 1.
	 */
	static String stripImages(String s, final Output out) {
		if (!s.contains("image")) {
			return s;
		}
		Map<String, String> images = new LinkedHashMap<>();
		Matcher d = IMAGE_DECL.matcher(s);
		while (d.find()) {
			images.put(d.group(2), d.group(1));
		}
		if (images.isEmpty()) {
			return s;
		}
		s = IMAGE_DECL.matcher(s).replaceAll("");
		StringBuilder b = new StringBuilder();
		int from = 0;
		Matcher c = IMAGE_CALL.matcher(s);
		while (c.find(from)) {
			String prefix = images.get(c.group(2));
			int open = s.indexOf('(', c.start());
			int close = open >= 0 ? matchParen(s, open) : -1;
			if (prefix == null || close < 0) {
				b.append(s, from, c.end());
				from = c.end();
				continue;
			}
			String fn = c.group(1);
			String repl = fn.equals("imageStore") ? "0"
				: fn.equals("imageSize") ? "ivec3(1)"
				: fn.equals("imageLoad") ? (prefix.equals("u") ? "uvec4(0u)" : prefix.equals("i") ? "ivec4(0)" : "vec4(0.0)")
				: prefix.equals("u") ? "0u" : prefix.equals("i") ? "0" : "0.0";
			b.append(s, from, c.start()).append(repl);
			from = close + 1;
		}
		out.notes.add("image load/store removed (" + images.keySet() + ")");
		return b.append(s.substring(from)).toString();
	}

	/** Line number (1-based) in {@link Output#source} where the translated body starts. */
	public static int bodyStartLine(final String source, final String body) {
		int at = source.lastIndexOf(body);
		int line = 1;
		for (int i = 0; i < at; i++) {
			if (source.charAt(i) == '\n') {
				line++;
			}
		}
		return line;
	}

	private static String renameIdentifiers(String s, final int version, final Output out) {
		// Single-pass identifier scanner rewrite for all reserved ES 3.00 identifiers
		s = replaceIdentMap(s, RENAMED_IDENT_MAP, null, false);
		// Rename `uniform sampler* texture;` AND non-sampler `texture` variables on ALL GLSL versions
		if (s.contains("texture")) {
			if (SAMPLER_TEXTURE_DECL.matcher(s).find()) {
				s = BARE_TEXTURE_IDENT.matcher(s).replaceAll("gtexture");
				out.notes.add("renamed sampler 'texture' to 'gtexture'");
			} else if (VAR_TEXTURE_DECL.matcher(s).find()) {
				s = BARE_TEXTURE_IDENT.matcher(s).replaceAll("iris_var_texture");
				out.notes.add("renamed variable 'texture' to 'iris_var_texture'");
			}
		}
		if (version < 130) {
			if (s.contains("smooth") && SMOOTH_VAR_DECL.matcher(s).find()) {
				s = replaceIdent(s, "smooth", "smooth_");
			}
			if (s.contains("flat") && FLAT_VAR_DECL.matcher(s).find()) {
				s = replaceIdent(s, "flat", "flat_");
			}
			for (int i = 0; i < NEW_BUILTINS_FOR_OLD_VERSIONS.length; i++) {
				String fn = NEW_BUILTINS_FOR_OLD_VERSIONS[i];
				if (s.contains(fn) && NEW_BUILTIN_DEF_PATTERNS[i].matcher(s).find()) {
					s = NEW_BUILTIN_CALL_PATTERNS[i].matcher(s).replaceAll("iris_user_" + fn + "$1");
					out.notes.add("renamed user function " + fn);
				}
			}
		}
		return s;
	}

	/** True if the source defines (not just calls) a function with this name. */
	static boolean definesFunction(final String s, final String name) {
		return Pattern.compile("\\b(?:void|float|int|uint|bool|[iu]?vec[234]|mat[234](?:x[234])?)\\s+" + name + "\\s*\\(")
			.matcher(s).find();
	}

	private static boolean isIdentStartChar(final char c) {
		return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_';
	}

	private static boolean isIdentPartChar(final char c) {
		return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '_';
	}

	/** Fast word-boundary identifier check without regex allocation. */
	private static boolean containsIdent(final String s, final String name) {
		int len = name.length();
		int n = s.length();
		int idx = s.indexOf(name);
		while (idx >= 0) {
			boolean leftOk = idx == 0 || !isIdentPartChar(s.charAt(idx - 1));
			int end = idx + len;
			boolean rightOk = end >= n || !isIdentPartChar(s.charAt(end));
			if (leftOk && rightOk) {
				return true;
			}
			idx = s.indexOf(name, idx + 1);
		}
		return false;
	}

	/** Word-boundary identifier check that ignores struct/vector member accesses ({@code .name}). */
	private static boolean containsBareIdent(final String s, final String name) {
		int len = name.length();
		int n = s.length();
		int idx = s.indexOf(name);
		while (idx >= 0) {
			boolean leftOk = idx == 0 || !isIdentPartChar(s.charAt(idx - 1));
			int end = idx + len;
			boolean rightOk = end >= n || !isIdentPartChar(s.charAt(end));
			if (leftOk && rightOk && prevNonWsChar(s, idx) != '.') {
				return true;
			}
			idx = s.indexOf(name, idx + 1);
		}
		return false;
	}

	private static char prevNonWsChar(final String s, final int pos) {
		for (int k = pos - 1; k >= 0; k--) {
			char c = s.charAt(k);
			if (c != ' ' && c != '\t' && c != '\n' && c != '\r') {
				return c;
			}
		}
		return '\0';
	}

	/** True if {@code pos} lies directly inside a {@code struct Name { ... }} member block. */
	private static boolean isInsideStructBody(final String s, final int pos) {
		int depth = 0;
		for (int i = pos - 1; i >= 0; i--) {
			char c = s.charAt(i);
			if (c == '}') {
				depth++;
			} else if (c == '{') {
				if (depth > 0) {
					depth--;
				} else {
					int k = i - 1;
					while (k >= 0 && (s.charAt(k) == ' ' || s.charAt(k) == '\t' || s.charAt(k) == '\n' || s.charAt(k) == '\r')) {
						k--;
					}
					if (k >= 0 && isIdentPartChar(s.charAt(k))) {
						int wEnd = k + 1;
						while (k >= 0 && isIdentPartChar(s.charAt(k))) {
							k--;
						}
						String word = s.substring(k + 1, wEnd);
						if (word.equals("struct")) {
							return true;
						}
						while (k >= 0 && (s.charAt(k) == ' ' || s.charAt(k) == '\t' || s.charAt(k) == '\n' || s.charAt(k) == '\r')) {
							k--;
						}
						if (k >= 0 && isIdentPartChar(s.charAt(k))) {
							int pEnd = k + 1;
							while (k >= 0 && isIdentPartChar(s.charAt(k))) {
								k--;
							}
							if (s.substring(k + 1, pEnd).equals("struct")) {
								return true;
							}
						}
					}
					return false;
				}
			}
		}
		return false;
	}

	/**
	 * True if {@code name} appears to be declared as a variable, parameter, or function in {@code s}
	 * (preceded by a type identifier rather than an operator or {@code return}/{@code case}, ignoring struct fields).
	 */
	private static boolean isDeclaredIdent(final String s, final String name) {
		int len = name.length();
		int n = s.length();
		int idx = s.indexOf(name);
		while (idx >= 0) {
			boolean leftOk = idx == 0 || !isIdentPartChar(s.charAt(idx - 1));
			int end = idx + len;
			boolean rightOk = end >= n || !isIdentPartChar(s.charAt(end));
			if (leftOk && rightOk && !isInsideStructBody(s, idx)) {
				int k = idx - 1;
				while (k >= 0 && (s.charAt(k) == ' ' || s.charAt(k) == '\t' || s.charAt(k) == '\n' || s.charAt(k) == '\r')) {
					k--;
				}
				if (k >= 0 && s.charAt(k) == ']') {
					int depth = 1;
					k--;
					while (k >= 0 && depth > 0) {
						char ch = s.charAt(k);
						if (ch == ']') {
							depth++;
						} else if (ch == '[') {
							depth--;
						}
						k--;
					}
					while (k >= 0 && (s.charAt(k) == ' ' || s.charAt(k) == '\t' || s.charAt(k) == '\n' || s.charAt(k) == '\r')) {
						k--;
					}
				}
				if (k >= 0 && isIdentPartChar(s.charAt(k))) {
					int wordEnd = k + 1;
					while (k >= 0 && isIdentPartChar(s.charAt(k))) {
						k--;
					}
					int wordStart = k + 1;
					if (isIdentStartChar(s.charAt(wordStart))) {
						String prev = s.substring(wordStart, wordEnd);
						if (!prev.equals("return") && !prev.equals("case") && !prev.equals("else") && !prev.equals("do")) {
							return true;
						}
					}
				}
			}
			idx = s.indexOf(name, idx + 1);
		}
		return false;
	}

	/** Single-pass word-boundary identifier replacement that skips member accesses ({@code .from}) and struct field declarations. */
	private static String replaceBareIdent(final String s, final String from, final String to) {
		int len = from.length();
		int n = s.length();
		int idx = s.indexOf(from);
		if (idx < 0) {
			return s;
		}
		StringBuilder sb = null;
		int pos = 0;
		while (idx >= 0) {
			boolean leftOk = idx == 0 || !isIdentPartChar(s.charAt(idx - 1));
			int end = idx + len;
			boolean rightOk = end >= n || !isIdentPartChar(s.charAt(end));
			if (leftOk && rightOk && prevNonWsChar(s, idx) != '.' && !isInsideStructBody(s, idx)) {
				if (sb == null) {
					sb = new StringBuilder(n + 32);
				}
				sb.append(s, pos, idx).append(to);
				pos = end;
				idx = s.indexOf(from, end);
			} else {
				idx = s.indexOf(from, idx + 1);
			}
		}
		if (sb == null) {
			return s;
		}
		return sb.append(s, pos, n).toString();
	}

	private static String replaceBareIfPresent(final String s, final String from, final String to,
		final StringBuilder decls, final String decl) {
		if (!containsBareIdent(s, from)) {
			return s;
		}
		ensureDecl(decls, decl);
		return replaceBareIdent(s, from, to);
	}

	/** Fast single-pass identifier replacement using indexOf + word-boundary checks (no regex). */
	static String replaceIdent(final String s, final String from, final String to) {
		int len = from.length();
		int n = s.length();
		int idx = s.indexOf(from);
		if (idx < 0) {
			return s;
		}
		StringBuilder sb = null;
		int pos = 0;
		while (idx >= 0) {
			boolean leftOk = idx == 0 || !isIdentPartChar(s.charAt(idx - 1));
			int end = idx + len;
			boolean rightOk = end >= n || !isIdentPartChar(s.charAt(end));
			if (leftOk && rightOk) {
				if (sb == null) {
					sb = new StringBuilder(n + 32);
				}
				sb.append(s, pos, idx).append(to);
				pos = end;
				idx = s.indexOf(from, end);
			} else {
				idx = s.indexOf(from, idx + 1);
			}
		}
		if (sb == null) {
			return s;
		}
		return sb.append(s, pos, n).toString();
	}

	/**
	 * Single-pass identifier scanner backed by an {@link IdentMap}. Returns {@code s} untouched
	 * (zero allocations) if no mapped identifier matches. When {@code requireCallParen} is true,
	 * only identifiers immediately followed by optional whitespace and {@code '('} are replaced.
	 */
	private static String replaceIdentMap(final String s, final IdentMap im, final StringBuilder decls,
		final boolean requireCallParen) {
		int n = s.length();
		int minLen = im.minLen;
		int maxLen = im.maxLen;
		StringBuilder sb = null;
		int from = 0;
		for (int i = 0; i < n; ) {
			char c = s.charAt(i);
			if (isIdentStartChar(c)) {
				int start = i;
				i++;
				while (i < n && isIdentPartChar(s.charAt(i))) {
					i++;
				}
				int len = i - start;
				if (len >= minLen && len <= maxLen && im.hasFirstChar(c)) {
					if (requireCallParen) {
						int k = i;
						while (k < n) {
							char ws = s.charAt(k);
							if (ws == ' ' || ws == '\t' || ws == '\n' || ws == '\r') {
								k++;
							} else {
								break;
							}
						}
						if (k >= n || s.charAt(k) != '(') {
							continue;
						}
					}
					Repl r = im.map.get(s.substring(start, i));
					if (r != null) {
						if (sb == null) {
							sb = new StringBuilder(n + 64);
						}
						sb.append(s, from, start).append(r.text);
						if (r.decl != null && decls != null) {
							ensureDecl(decls, r.decl);
						}
						from = i;
					}
				}
			} else if (c >= '0' && c <= '9') {
				i++;
				while (i < n && isIdentPartChar(s.charAt(i))) {
					i++;
				}
			} else {
				i++;
			}
		}
		if (sb == null) {
			return s;
		}
		return sb.append(s, from, n).toString();
	}

	private static String qualifiers(String s, final boolean vertex, final int version) {
		if (vertex && s.contains("attribute")) {
			s = replaceIdent(s, "attribute", "in");
		}
		if (s.contains("varying")) {
			s = replaceIdent(s, "varying", vertex ? "out" : "in");
		}
		if (s.contains("noperspective")) {
			s = replaceIdent(s, "noperspective", "");
		}
		return s;
	}

	private static String textureFunctions(String s, final int version) {
		// Single-pass identifier scanner for simple legacy texture and GLSL 4.50 derivative functions
		s = replaceIdentMap(s, SIMPLE_FUNC_MAP, null, true);
		// shadow2DLod(s, coord, lod) -> vec4(texture(s, coord)) (ES 3.00 has no textureLod(sampler2DShadow))
		if (s.contains("shadow2DLod")) {
			s = rewriteShadowLodCalls(s, "shadow2DLod", "vec4(texture(", "))");
		}
		if (s.contains("shadow2DProjLod")) {
			s = rewriteShadowLodCalls(s, "shadow2DProjLod", "vec4(textureProj(", "))");
		}
		if (s.contains("shadow2DProj")) {
			s = wrapCalls(s, "shadow2DProj", "vec4(textureProj(", "))");
		}
		if (s.contains("shadow2D")) {
			s = wrapCalls(s, "shadow2D", "vec4(texture(", "))");
		}
		// Rewrite textureLod/textureGrad/textureLodOffset on sampler*Shadow uniforms to ES 3.00 texture/textureOffset
		if (s.contains("Shadow")) {
			Set<String> shadowSamplers = new HashSet<>();
			Matcher shm = SHADOW_SAMPLER_DECL.matcher(s);
			while (shm.find()) {
				shadowSamplers.add(shm.group(1));
			}
			if (!shadowSamplers.isEmpty()) {
				if (s.contains("textureLodOffset")) {
					s = stripShadowLodForSamplers(s, "textureLodOffset", "textureOffset", shadowSamplers, true);
				}
				if (s.contains("textureLod")) {
					s = stripShadowLodForSamplers(s, "textureLod", "texture", shadowSamplers, false);
				}
				if (s.contains("textureGrad")) {
					s = stripShadowLodForSamplers(s, "textureGrad", "texture", shadowSamplers, false);
				}
			}
		}
		return s;
	}

	/** Rewrites `shadow2DLod(s, coord, lod)` dropping the 3rd (lod) argument, recursively handling nesting. */
	private static String rewriteShadowLodCalls(final String s, final String name, final String prefix, final String suffix) {
		Pattern p = callPattern(name);
		Matcher m = p.matcher(s);
		if (!m.find()) {
			return s;
		}
		StringBuilder out = new StringBuilder(s.length());
		int from = 0;
		m.reset();
		while (m.find(from)) {
			int open = m.end() - 1;
			int close = matchParen(s, open);
			if (close < 0) {
				break;
			}
			String inner = rewriteShadowLodCalls(s.substring(open + 1, close), name, prefix, suffix);
			List<String> args = splitTopLevel(inner, ',');
			String keptArgs = args.size() >= 2 ? args.get(0).trim() + ", " + args.get(1).trim() : inner;
			out.append(s, from, m.start()).append(prefix).append(keptArgs).append(suffix);
			from = close + 1;
		}
		return out.append(s, from, s.length()).toString();
	}

	private static String stripShadowLodForSamplers(final String s, final String callName, final String targetName,
		final Set<String> shadowSamplers, final boolean keepFourthArg) {
		Pattern p = callPattern(callName);
		Matcher m = p.matcher(s);
		if (!m.find()) {
			return s;
		}
		StringBuilder out = new StringBuilder(s.length());
		int from = 0;
		m.reset();
		while (m.find(from)) {
			int open = m.end() - 1;
			int close = matchParen(s, open);
			if (close < 0) {
				break;
			}
			String inner = stripShadowLodForSamplers(s.substring(open + 1, close), callName, targetName, shadowSamplers, keepFourthArg);
			List<String> args = splitTopLevel(inner, ',');
			if (args.size() >= 3 && shadowSamplers.contains(args.get(0).trim())) {
				out.append(s, from, m.start()).append(targetName).append('(')
					.append(args.get(0).trim()).append(", ").append(args.get(1).trim());
				if (keepFourthArg && args.size() >= 4) {
					out.append(", ").append(args.get(3).trim());
				}
				out.append(')');
			} else {
				out.append(s, from, open + 1).append(inner).append(')');
			}
			from = close + 1;
		}
		return out.append(s, from, s.length()).toString();
	}

	/** Replaces every call {@code name(args)} with {@code prefix + args + suffix} (balanced & nested parens). */
	static String wrapCalls(final String s, final String name, final String prefix, final String suffix) {
		Pattern p = callPattern(name);
		Matcher m = p.matcher(s);
		if (!m.find()) {
			return s;
		}
		StringBuilder out = new StringBuilder(s.length() + 16);
		int from = 0;
		m.reset();
		while (m.find(from)) {
			int open = m.end() - 1;
			int close = matchParen(s, open);
			if (close < 0) {
				break;
			}
			String inner = wrapCalls(s.substring(open + 1, close), name, prefix, suffix);
			out.append(s, from, m.start()).append(prefix).append(inner).append(suffix);
			from = close + 1;
		}
		out.append(s.substring(from));
		return out.toString();
	}

	static int matchParen(final String s, final int open) {
		int level = 0;
		for (int i = open; i < s.length(); i++) {
			char c = s.charAt(i);
			if (c == '(') {
				level++;
			} else if (c == ')') {
				level--;
				if (level == 0) {
					return i;
				}
			}
		}
		return -1;
	}

	private static int matchBracket(final String s, final int open) {
		int level = 0;
		for (int i = open; i < s.length(); i++) {
			char c = s.charAt(i);
			if (c == '[') {
				level++;
			} else if (c == ']') {
				level--;
				if (level == 0) {
					return i;
				}
			}
		}
		return -1;
	}

	private static String fixedFunction(String s, final boolean vertex, final boolean gbuffers, final boolean entity, final StringBuilder decls) {
		if (vertex && s.contains("ftransform")) {
			String before = s;
			s = FTRANSFORM.matcher(s).replaceAll("(iris_ProjectionMatrix * iris_ModelViewMatrix * vec4(iris_Position, 1.0))");
			if (!s.equals(before)) {
				ensureDecl(decls, "uniform mat4 iris_ProjectionMatrix;\nuniform mat4 iris_ModelViewMatrix;\nin vec3 iris_Position;\n");
			}
		}
		if (s.contains("gl_")) {
			s = replaceIdentMap(s, vertex ? FIXED_VERT_MAP : FIXED_FRAG_MAP, decls, false);
			s = texCoordArray(s, decls, vertex ? "out" : "in");
		}

		if (s.contains("gl_TextureMatrix")) {
			final boolean dynTex0 = gbuffers && entity;
			final String texMat0 = dynTex0 ? "iris_DynTextureMat" : "iris_TextureMatrix0";
			final String texMat0Decl = dynTex0 ? DYNAMIC_TRANSFORMS_UBO : "uniform mat4 iris_TextureMatrix0;\n";
			// Constant gl_TextureMatrix[0] -> iris_DynTextureMat (entity) / iris_TextureMatrix0, [1] & [2] -> iris_TextureMatrix1, [3+] -> mat4(1.0)
			Matcher tm = TEXTURE_MATRIX_CONST.matcher(s);
			StringBuilder out = new StringBuilder(s.length());
			int from = 0;
			boolean need0 = false;
			boolean need1 = false;
			while (tm.find()) {
				int idx = Integer.parseInt(tm.group(1));
				String repl;
				if (idx == 0) {
					repl = texMat0;
					need0 = true;
				} else if (idx == 1 || idx == 2) {
					repl = "iris_TextureMatrix1";
					need1 = true;
				} else {
					repl = "mat4(1.0)";
				}
				out.append(s, from, tm.start()).append(repl);
				from = tm.end();
			}
			s = out.append(s, from, s.length()).toString();
			if (need0) {
				ensureDecl(decls, texMat0Decl);
			}
			if (need1) {
				ensureDecl(decls, "uniform mat4 iris_TextureMatrix1;\n");
			}
			// Dynamic gl_TextureMatrix[expr] -> iris_textureMatrix(expr)
			if (s.contains("gl_TextureMatrix")) {
				Matcher dyn = TEXTURE_MATRIX_DYN.matcher(s);
				StringBuilder dout = new StringBuilder(s.length());
				int dfrom = 0;
				boolean anyDyn = false;
				while (dyn.find(dfrom)) {
					int open = dyn.end() - 1;
					int close = matchBracket(s, open);
					if (close < 0) {
						break;
					}
					anyDyn = true;
					dout.append(s, dfrom, dyn.start()).append("iris_textureMatrix(")
						.append(s, open + 1, close).append(')');
					dfrom = close + 1;
				}
				if (anyDyn) {
					s = dout.append(s, dfrom, s.length()).toString();
					ensureDecl(decls, texMat0Decl + "uniform mat4 iris_TextureMatrix1;\n");
					ensureDecl(decls,
						"mat4 iris_textureMatrix(int i) { return i == 0 ? " + texMat0 + " : (i == 1 || i == 2) ? iris_TextureMatrix1 : mat4(1.0); }\n");
				}
			}
		}
		if (s.contains("gl_Fog")) {
			s = s.replace("gl_Fog.color", "iris_FogColor").replace("gl_Fog.start", "iris_FogStart")
				.replace("gl_Fog.end", "iris_FogEnd").replace("gl_Fog.density", "iris_FogDensity").replace("gl_Fog.scale", "iris_FogScale");
			ensureDecl(decls, "uniform vec4 iris_FogColor;\nuniform float iris_FogStart;\nuniform float iris_FogEnd;\n"
				+ "uniform float iris_FogDensity;\nuniform float iris_FogScale;\n");
		}
		return s;
	}

	private static String texCoordArray(final String s, final StringBuilder decls, final String qualifier) {
		if (!s.contains("gl_TexCoord")) {
			return s;
		}
		Matcher m = TEX_COORD.matcher(s);
		TreeSet<Integer> used = new TreeSet<>();
		while (m.find()) {
			used.add(Integer.parseInt(m.group(1)));
		}
		if (used.isEmpty()) {
			return s;
		}
		for (int i : used) {
			decls.append(qualifier).append(" vec4 iris_TexCoord").append(i).append(";\n");
		}
		return TEX_COORD.matcher(s).replaceAll("iris_TexCoord$1");
	}

	private static String replaceIfPresent(final String s, final String from, final String to) {
		return s.contains(from) ? replaceIdent(s, from, to) : s;
	}

	private static String replaceIfPresent(final String s, final String from, final String to, final StringBuilder decls, final String decl) {
		if (!containsIdent(s, from)) {
			return s;
		}
		ensureDecl(decls, decl);
		return replaceIdent(s, from, to);
	}

	/**
	 * Assigns explicit {@code layout(location = N)} to every fragment output (handling
	 * {@code gl_FragColor}, {@code gl_FragData[n]}, comma-separated {@code out} lists, array outputs,
	 * and initialized outputs) and records both output names and GLSL base types on {@code out}.
	 */
	private static String fragmentOutputs(String s, final Output out, final StringBuilder decls, final StringBuilder fragInit) {
		TreeSet<Integer> used = new TreeSet<>();
		if (s.contains("gl_FragData")) {
			Matcher m = FRAG_DATA.matcher(s);
			while (m.find()) {
				used.add(Integer.parseInt(m.group(1)));
			}
		}
		if (s.contains("gl_FragColor") && FRAG_COLOR.matcher(s).find()) {
			s = replaceIdent(s, "gl_FragColor", "iris_FragData0");
			used.add(0);
		}
		if (!used.isEmpty()) {
			s = FRAG_DATA.matcher(s).replaceAll("iris_FragData$1");
			for (int i : used) {
				decls.append("layout(location = ").append(i).append(") out vec4 iris_FragData").append(i).append(";\n");
				out.outputsByLocation.put(i, "iris_FragData" + i);
				out.outputTypesByLocation.put(i, "vec4");
			}
			out.fragOutputs = used.last() + 1;
			return s;
		}

		// Collect explicitly assigned locations first so auto-assigned locations never collide with them
		Set<Integer> explicitLocs = new HashSet<>();
		scanExplicitOutLocations(s, explicitLocs);

		StringBuilder rebuilt = new StringBuilder(s.length() + 64);
		int depth = 0;
		int parens = 0;
		int stmtStart = 0;
		int nextLoc = 0;
		int maxLoc = -1;
		int n = s.length();
		for (int i = 0; i < n; i++) {
			char c = s.charAt(i);
			if (c == '(') {
				parens++;
			} else if (c == ')') {
				parens--;
			} else if (c == '{') {
				if (depth == 0) {
					rebuilt.append(s, stmtStart, i + 1);
					stmtStart = i + 1;
				}
				depth++;
			} else if (c == '}') {
				depth--;
				if (depth == 0) {
					rebuilt.append(s, stmtStart, i + 1);
					stmtStart = i + 1;
				}
			} else if (c == ';' && depth == 0 && parens == 0) {
				String stmt = s.substring(stmtStart, i + 1);
				String trimmed = stmt.trim();
				Matcher d = STAGE_VARYING_STMT.matcher(trimmed);
				if (d.matches() && d.group(3).equals("out")) {
					String layout = d.group(1) == null ? "" : d.group(1);
					String quals = d.group(2) == null ? "" : d.group(2);
					String type = d.group(4);
					String declList = d.group(5);
					Matcher locM = LOCATION_QUAL.matcher(layout);
					int baseLoc = locM.find() ? Integer.parseInt(locM.group(1)) : -1;
					int lead = stmt.indexOf(trimmed);
					String indent = lead > 0 ? stmt.substring(0, lead) : "";
					List<String> items = splitTopLevel(declList, ',');
					StringBuilder rep = new StringBuilder();
					for (int k = 0; k < items.size(); k++) {
						String item = items.get(k).trim();
						if (item.isEmpty()) {
							continue;
						}
						int eq = topLevelIndexOf(item, '=');
						String declPart = eq >= 0 ? item.substring(0, eq).trim() : item;
						String initExpr = eq >= 0 ? item.substring(eq + 1).trim() : null;
						Matcher am = ARRAY_SIZE.matcher(declPart);
						if (!am.find()) {
							continue;
						}
						String varName = am.group(1);
						if (varName.startsWith("gl_")) {
							continue;
						}
						int arrayLen = am.group(2) != null ? Math.max(1, Integer.parseInt(am.group(2))) : 1;
						String arraySuffix = am.group(2) != null ? "[" + am.group(2) + "]" : "";
						int loc;
						if (baseLoc >= 0 && k == 0) {
							loc = baseLoc;
						} else {
							while (explicitLocs.contains(nextLoc)) {
								nextLoc++;
							}
							loc = nextLoc;
							nextLoc += arrayLen;
						}
						for (int a = 0; a < arrayLen; a++) {
							int slot = loc + a;
							explicitLocs.add(slot);
							maxLoc = Math.max(maxLoc, slot);
							out.outputsByLocation.put(slot, arrayLen > 1 ? varName + "[" + a + "]" : varName);
							out.outputTypesByLocation.put(slot, type);
						}
						String locLayout = (baseLoc >= 0 && k == 0 && !layout.isEmpty()) ? layout : "layout(location = " + loc + ") ";
						rep.append(indent).append(locLayout).append(quals).append("out ").append(type).append(' ')
							.append(varName).append(arraySuffix).append(";\n");
						if (initExpr != null) {
							fragInit.append("    ").append(varName).append(" = ").append(initExpr).append(";\n");
						}
					}
					rebuilt.append(rep);
				} else {
					rebuilt.append(stmt);
				}
				stmtStart = i + 1;
			}
		}
		rebuilt.append(s, stmtStart, n);
		out.fragOutputs = maxLoc + 1;
		return rebuilt.toString();
	}

	private static void scanExplicitOutLocations(final String s, final Set<Integer> locs) {
		int depth = 0;
		int parens = 0;
		int stmtStart = 0;
		int n = s.length();
		for (int i = 0; i < n; i++) {
			char c = s.charAt(i);
			if (c == '(') {
				parens++;
			} else if (c == ')') {
				parens--;
			} else if (c == '{') {
				if (depth == 0) {
					stmtStart = i + 1;
				}
				depth++;
			} else if (c == '}') {
				depth--;
				if (depth == 0) {
					stmtStart = i + 1;
				}
			} else if (c == ';' && depth == 0 && parens == 0) {
				String trimmed = s.substring(stmtStart, i + 1).trim();
				Matcher d = STAGE_VARYING_STMT.matcher(trimmed);
				if (d.matches() && d.group(3).equals("out") && d.group(1) != null) {
					Matcher locM = LOCATION_QUAL.matcher(d.group(1));
					if (locM.find()) {
						int base = Integer.parseInt(locM.group(1));
						Matcher am = ARRAY_SIZE.matcher(d.group(5).trim());
						int len = am.find() && am.group(2) != null ? Math.max(1, Integer.parseInt(am.group(2))) : 1;
						for (int k = 0; k < len; k++) {
							locs.add(base + k);
						}
					}
				}
				stmtStart = i + 1;
			}
		}
	}

	private static String stripUniformInitializers(final String s) {
		if (!s.contains("uniform")) {
			return s;
		}
		return UNIFORM_INIT.matcher(s).replaceAll("$1;");
	}

	/**
	 * Moves initializers of global, non-const variables into the start of the pack's main
	 * ({@code iris_pack_main} when wrapped, otherwise {@code main}). Desktop GLSL allows any
	 * expression at global scope; ES 3.00 requires a constant expression.
	 */
	static String moveGlobalInitializers(final String s, final Output out) {
		StringBuilder kept = new StringBuilder(s.length());
		StringBuilder moved = new StringBuilder();
		int depth = 0;
		int parens = 0;
		int stmtStart = 0;
		int n = s.length();
		for (int i = 0; i < n; i++) {
			char c = s.charAt(i);
			if (c == '(') {
				parens++;
			} else if (c == ')') {
				parens--;
			} else if (c == '{') {
				if (depth == 0) {
					kept.append(s, stmtStart, i + 1);
					stmtStart = i + 1;
				}
				depth++;
				continue;
			} else if (c == '}') {
				depth--;
				if (depth == 0) {
					kept.append(s, stmtStart, i + 1);
					stmtStart = i + 1;
				}
				continue;
			}
			if (depth == 0 && parens == 0 && c == ';') {
				String stmt = s.substring(stmtStart, i + 1);
				kept.append(splitGlobal(stmt, moved));
				stmtStart = i + 1;
			}
		}
		kept.append(s.substring(stmtStart));
		if (moved.length() == 0) {
			return kept.toString();
		}
		String result = kept.toString();
		// Prefer iris_pack_main / wrapper main so moved initializers run AFTER mc_Entity / at_tangent / iris_FragDepth setup
		Matcher main = WRAPPER_MAIN_DECL.matcher(result);
		if (!main.find()) {
			main = MAIN_DECL.matcher(result);
			if (!main.find()) {
				out.notes.add("no main(): global initializers left in place");
				return s;
			}
		}
		out.notes.add("moved global initializers into main()");
		return result.substring(0, main.end()) + "\n" + moved + result.substring(main.end());
	}

	/** One global statement: returns what stays global; appends assignments to {@code moved}. */
	private static String splitGlobal(final String stmt, final StringBuilder moved) {
		String trimmed = stmt.trim();
		if (!trimmed.contains("=") || trimmed.startsWith("const ") || trimmed.startsWith("uniform ") || trimmed.startsWith("in ")
			|| trimmed.startsWith("out ") || trimmed.startsWith("layout") || trimmed.startsWith("struct") || trimmed.startsWith("precision")) {
			return stmt;
		}
		Matcher type = TYPE_START.matcher(trimmed);
		if (!type.find()) {
			return stmt;
		}
		String typeText = trimmed.substring(0, type.end());
		String rest = trimmed.substring(type.end(), trimmed.length() - 1);
		if (rest.trim().startsWith("(")) {
			return stmt;
		}
		if (isConstantLooking(rest)) {
			return stmt;
		}
		List<String> declarators = splitTopLevel(rest, ',');
		StringBuilder global = new StringBuilder();
		for (String declarator : declarators) {
			int eq = topLevelIndexOf(declarator, '=');
			String name = eq < 0 ? declarator.trim() : declarator.substring(0, eq).trim();
			if (global.length() > 0) {
				global.append(", ");
			}
			global.append(name);
			if (eq >= 0) {
				String bare = ARRAY_SUFFIX.matcher(name).replaceAll("").trim();
				moved.append("    ").append(bare).append(" = ").append(declarator.substring(eq + 1).trim()).append(";\n");
			}
		}
		int lead = stmt.indexOf(trimmed);
		return stmt.substring(0, Math.max(lead, 0)) + typeText + " " + global + ";";
	}

	private static final Set<String> CONSTANT_IDENTIFIERS = new HashSet<>(Arrays.asList(
		"float", "int", "uint", "bool", "vec2", "vec3", "vec4", "ivec2", "ivec3", "ivec4", "uvec2", "uvec3", "uvec4",
		"bvec2", "bvec3", "bvec4", "mat2", "mat3", "mat4", "mat2x2", "mat2x3", "mat2x4", "mat3x2", "mat3x3", "mat3x4",
		"mat4x2", "mat4x3", "mat4x4", "true", "false",
		"abs", "sign", "floor", "ceil", "fract", "mod", "min", "max", "clamp", "mix", "step", "smoothstep", "sqrt",
		"inversesqrt", "pow", "exp", "exp2", "log", "log2", "sin", "cos", "tan", "asin", "acos", "atan", "radians",
		"degrees", "length", "normalize", "dot", "cross"));

	/** True if an initializer only uses literals, constructors and built-in math (so ES accepts it globally). */
	static boolean isConstantLooking(final String declaratorsAndInitializers) {
		int eq = declaratorsAndInitializers.indexOf('=');
		if (eq < 0) {
			return false;
		}
		for (String t : GlslPreprocessor.tokenize(declaratorsAndInitializers.substring(eq + 1))) {
			if (GlslPreprocessor.isIdentStart(t.charAt(0)) && !CONSTANT_IDENTIFIERS.contains(t)) {
				return false;
			}
		}
		return true;
	}

	static List<String> splitTopLevel(final String s, final char separator) {
		List<String> parts = new ArrayList<>();
		int level = 0;
		int start = 0;
		for (int i = 0; i < s.length(); i++) {
			char c = s.charAt(i);
			if (c == '(' || c == '[' || c == '{') {
				level++;
			} else if (c == ')' || c == ']' || c == '}') {
				level--;
			} else if (c == separator && level == 0) {
				parts.add(s.substring(start, i));
				start = i + 1;
			}
		}
		parts.add(s.substring(start));
		return parts;
	}

	private static int topLevelIndexOf(final String s, final char target) {
		int level = 0;
		for (int i = 0; i < s.length(); i++) {
			char c = s.charAt(i);
			if (c == '(' || c == '[' || c == '{') {
				level++;
			} else if (c == ')' || c == ']' || c == '}') {
				level--;
			} else if (c == target && level == 0) {
				boolean comparison = (i + 1 < s.length() && s.charAt(i + 1) == '=') || (i > 0 && "=!<>".indexOf(s.charAt(i - 1)) >= 0);
				if (!comparison) {
					return i;
				}
			}
		}
		return -1;
	}

	private static String polyfills(final String s) {
		StringBuilder p = new StringBuilder();
		if (usesCall(s, "fma") && !definesFunction(s, "fma")) {
			p.append("float fma(float a, float b, float c) { return a * b + c; }\n")
				.append("vec2 fma(vec2 a, vec2 b, vec2 c) { return a * b + c; }\n")
				.append("vec3 fma(vec3 a, vec3 b, vec3 c) { return a * b + c; }\n")
				.append("vec4 fma(vec4 a, vec4 b, vec4 c) { return a * b + c; }\n");
		}
		if (usesCall(s, "packUnorm4x8") && !definesFunction(s, "packUnorm4x8")) {
			p.append("uint packUnorm4x8(vec4 v) { uvec4 u = uvec4(round(clamp(v, 0.0, 1.0) * 255.0)); return u.x | (u.y << 8u) | (u.z << 16u) | (u.w << 24u); }\n");
		}
		if (usesCall(s, "unpackUnorm4x8") && !definesFunction(s, "unpackUnorm4x8")) {
			p.append("vec4 unpackUnorm4x8(uint p) { return vec4(uvec4(p, p >> 8u, p >> 16u, p >> 24u) & 255u) / 255.0; }\n");
		}
		if (usesCall(s, "packSnorm4x8") && !definesFunction(s, "packSnorm4x8")) {
			p.append("uint packSnorm4x8(vec4 v) { uvec4 u = uvec4(ivec4(round(clamp(v, -1.0, 1.0) * 127.0)) & 255); return u.x | (u.y << 8u) | (u.z << 16u) | (u.w << 24u); }\n");
		}
		if (usesCall(s, "unpackSnorm4x8") && !definesFunction(s, "unpackSnorm4x8")) {
			p.append("vec4 unpackSnorm4x8(uint p) { ivec4 i = ivec4(uvec4(p << 24u, p << 16u, p << 8u, p)) >> 24; return clamp(vec4(i) / 127.0, -1.0, 1.0); }\n");
		}
		if (usesCall(s, "findMSB") && !definesFunction(s, "findMSB")) {
			p.append("int findMSB(uint v) { if (v == 0u) return -1; int r = 0;\n")
				.append("  if ((v & 0xFFFF0000u) != 0u) { v >>= 16u; r += 16; }\n")
				.append("  if ((v & 0x0000FF00u) != 0u) { v >>= 8u; r += 8; }\n")
				.append("  if ((v & 0x000000F0u) != 0u) { v >>= 4u; r += 4; }\n")
				.append("  if ((v & 0x0000000Cu) != 0u) { v >>= 2u; r += 2; }\n")
				.append("  if ((v & 0x00000002u) != 0u) { r += 1; } return r; }\n")
				.append("int findMSB(int v) { return findMSB(uint(v < 0 ? ~v : v)); }\n")
				.append("ivec2 findMSB(ivec2 v) { return ivec2(findMSB(v.x), findMSB(v.y)); }\n")
				.append("ivec3 findMSB(ivec3 v) { return ivec3(findMSB(v.x), findMSB(v.y), findMSB(v.z)); }\n")
				.append("ivec4 findMSB(ivec4 v) { return ivec4(findMSB(v.x), findMSB(v.y), findMSB(v.z), findMSB(v.w)); }\n")
				.append("ivec2 findMSB(uvec2 v) { return ivec2(findMSB(v.x), findMSB(v.y)); }\n")
				.append("ivec3 findMSB(uvec3 v) { return ivec3(findMSB(v.x), findMSB(v.y), findMSB(v.z)); }\n")
				.append("ivec4 findMSB(uvec4 v) { return ivec4(findMSB(v.x), findMSB(v.y), findMSB(v.z), findMSB(v.w)); }\n");
		}
		if (usesCall(s, "findLSB") && !definesFunction(s, "findLSB")) {
			p.append("int findLSB(uint v) { if (v == 0u) return -1; int r = 0;\n")
				.append("  if ((v & 0x0000FFFFu) == 0u) { v >>= 16u; r += 16; }\n")
				.append("  if ((v & 0x000000FFu) == 0u) { v >>= 8u; r += 8; }\n")
				.append("  if ((v & 0x0000000Fu) == 0u) { v >>= 4u; r += 4; }\n")
				.append("  if ((v & 0x00000003u) == 0u) { v >>= 2u; r += 2; }\n")
				.append("  if ((v & 0x00000001u) == 0u) { r += 1; } return r; }\n")
				.append("int findLSB(int v) { return findLSB(uint(v)); }\n")
				.append("ivec2 findLSB(ivec2 v) { return ivec2(findLSB(v.x), findLSB(v.y)); }\n")
				.append("ivec3 findLSB(ivec3 v) { return ivec3(findLSB(v.x), findLSB(v.y), findLSB(v.z)); }\n")
				.append("ivec4 findLSB(ivec4 v) { return ivec4(findLSB(v.x), findLSB(v.y), findLSB(v.z), findLSB(v.w)); }\n")
				.append("ivec2 findLSB(uvec2 v) { return ivec2(findLSB(v.x), findLSB(v.y)); }\n")
				.append("ivec3 findLSB(uvec3 v) { return ivec3(findLSB(v.x), findLSB(v.y), findLSB(v.z)); }\n")
				.append("ivec4 findLSB(uvec4 v) { return ivec4(findLSB(v.x), findLSB(v.y), findLSB(v.z), findLSB(v.w)); }\n");
		}
		if (usesCall(s, "bitfieldExtract") && !definesFunction(s, "bitfieldExtract")) {
			p.append("uint bitfieldExtract(uint v, int o, int b) { if (b <= 0 || o >= 32) return 0u; uint s = v >> uint(o); return b >= 32 ? s : (s & ((1u << uint(b)) - 1u)); }\n")
				.append("int bitfieldExtract(int v, int o, int b) { if (b <= 0 || o >= 32) return 0; uint u = bitfieldExtract(uint(v), o, b); int sh = 32 - min(b, 32); return (int(u) << sh) >> sh; }\n")
				.append("ivec2 bitfieldExtract(ivec2 v, int o, int b) { return ivec2(bitfieldExtract(v.x, o, b), bitfieldExtract(v.y, o, b)); }\n")
				.append("ivec3 bitfieldExtract(ivec3 v, int o, int b) { return ivec3(bitfieldExtract(v.x, o, b), bitfieldExtract(v.y, o, b), bitfieldExtract(v.z, o, b)); }\n")
				.append("ivec4 bitfieldExtract(ivec4 v, int o, int b) { return ivec4(bitfieldExtract(v.x, o, b), bitfieldExtract(v.y, o, b), bitfieldExtract(v.z, o, b), bitfieldExtract(v.w, o, b)); }\n")
				.append("uvec2 bitfieldExtract(uvec2 v, int o, int b) { return uvec2(bitfieldExtract(v.x, o, b), bitfieldExtract(v.y, o, b)); }\n")
				.append("uvec3 bitfieldExtract(uvec3 v, int o, int b) { return uvec3(bitfieldExtract(v.x, o, b), bitfieldExtract(v.y, o, b), bitfieldExtract(v.z, o, b)); }\n")
				.append("uvec4 bitfieldExtract(uvec4 v, int o, int b) { return uvec4(bitfieldExtract(v.x, o, b), bitfieldExtract(v.y, o, b), bitfieldExtract(v.z, o, b), bitfieldExtract(v.w, o, b)); }\n");
		}
		if (usesCall(s, "bitfieldInsert") && !definesFunction(s, "bitfieldInsert")) {
			p.append("uint bitfieldInsert(uint base, uint ins, int o, int b) { if (b <= 0 || o >= 32) return base; uint mask = (b >= 32 ? 0xFFFFFFFFu : ((1u << uint(b)) - 1u)) << uint(o); return (base & ~mask) | ((ins << uint(o)) & mask); }\n")
				.append("int bitfieldInsert(int base, int ins, int o, int b) { return int(bitfieldInsert(uint(base), uint(ins), o, b)); }\n");
		}
		if (usesCall(s, "bitfieldReverse") && !definesFunction(s, "bitfieldReverse")) {
			p.append("uint bitfieldReverse(uint v) { v = ((v >> 1u) & 0x55555555u) | ((v & 0x55555555u) << 1u); v = ((v >> 2u) & 0x33333333u) | ((v & 0x33333333u) << 2u); v = ((v >> 4u) & 0x0F0F0F0Fu) | ((v & 0x0F0F0F0Fu) << 4u); v = ((v >> 8u) & 0x00FF00FFu) | ((v & 0x00FF00FFu) << 8u); return (v >> 16u) | (v << 16u); }\n")
				.append("int bitfieldReverse(int v) { return int(bitfieldReverse(uint(v))); }\n");
		}
		if (usesCall(s, "bitCount") && !definesFunction(s, "bitCount")) {
			p.append("int bitCount(uint v) { v = v - ((v >> 1u) & 0x55555555u); v = (v & 0x33333333u) + ((v >> 2u) & 0x33333333u); return int((((v + (v >> 4u)) & 0x0F0F0F0Fu) * 0x01010101u) >> 24u); }\n")
				.append("int bitCount(int v) { return bitCount(uint(v)); }\n")
				.append("ivec2 bitCount(ivec2 v) { return ivec2(bitCount(v.x), bitCount(v.y)); }\n")
				.append("ivec3 bitCount(ivec3 v) { return ivec3(bitCount(v.x), bitCount(v.y), bitCount(v.z)); }\n")
				.append("ivec4 bitCount(ivec4 v) { return ivec4(bitCount(v.x), bitCount(v.y), bitCount(v.z), bitCount(v.w)); }\n")
				.append("ivec2 bitCount(uvec2 v) { return ivec2(bitCount(v.x), bitCount(v.y)); }\n")
				.append("ivec3 bitCount(uvec3 v) { return ivec3(bitCount(v.x), bitCount(v.y), bitCount(v.z)); }\n")
				.append("ivec4 bitCount(uvec4 v) { return ivec4(bitCount(v.x), bitCount(v.y), bitCount(v.z), bitCount(v.w)); }\n");
		}
		if (usesCall(s, "textureGather") && !definesFunction(s, "textureGather")) {
			p.append("vec4 iris_gather(sampler2D s, vec2 uv, int c) { vec2 size = vec2(textureSize(s, 0)); vec2 base = uv * size - 0.5; ivec2 i = ivec2(floor(base));\n")
				.append("  ivec2 lim = textureSize(s, 0) - 1;\n")
				.append("  return vec4(texelFetch(s, clamp(i + ivec2(0, 1), ivec2(0), lim), 0)[c], texelFetch(s, clamp(i + ivec2(1, 1), ivec2(0), lim), 0)[c],\n")
				.append("              texelFetch(s, clamp(i + ivec2(1, 0), ivec2(0), lim), 0)[c], texelFetch(s, clamp(i, ivec2(0), lim), 0)[c]); }\n")
				.append("vec4 textureGather(sampler2D s, vec2 uv) { return iris_gather(s, uv, 0); }\n")
				.append("vec4 textureGather(sampler2D s, vec2 uv, int c) { return iris_gather(s, uv, c); }\n");
		}
		return p.toString();
	}

	private static boolean usesCall(final String s, final String name) {
		int len = name.length();
		int n = s.length();
		int idx = s.indexOf(name);
		while (idx >= 0) {
			boolean leftOk = idx == 0 || !isIdentPartChar(s.charAt(idx - 1));
			int end = idx + len;
			if (leftOk && (end >= n || !isIdentPartChar(s.charAt(end)))) {
				int k = end;
				while (k < n) {
					char ws = s.charAt(k);
					if (ws == ' ' || ws == '\t' || ws == '\n' || ws == '\r') {
						k++;
					} else {
						break;
					}
				}
				if (k < n && s.charAt(k) == '(') {
					return true;
				}
			}
			idx = s.indexOf(name, idx + 1);
		}
		return false;
	}

	/**
	 * Conservative upfront int->float coercion pass for ES 3.00. Rewrites unambiguous desktop-GLSL
	 * implicit int/ivec -> float/vec conversions (mod, textureLod, float builtins, mixed arithmetic,
	 * ternary, assignments, declarations, returns, array/struct constructors, and unambiguous user calls)
	 * while strictly preserving bitwise ops, modulo %, array indices, texelFetch/textureSize, for-loops,
	 * switch cases, int==int comparisons, uint ops, and out/inout arguments. Never inserts newlines so
	 * line numbers remain exact for GlslFixer fallback.
	 */
	static String coerceIntFloat(final String s, final String decls, final String polyfills) {
		if (s == null || s.isEmpty()) {
			return s;
		}
		return new IntFloatCoercer(s, decls, polyfills).run();
	}

	private static final class IntFloatCoercer {
		private static final int TK_EOF = 0;
		private static final int TK_IDENT = 1;
		private static final int TK_INT = 2;
		private static final int TK_UINT = 3;
		private static final int TK_FLOAT = 4;
		private static final int TK_LPAREN = 5;
		private static final int TK_RPAREN = 6;
		private static final int TK_LBRACE = 7;
		private static final int TK_RBRACE = 8;
		private static final int TK_LBRACK = 9;
		private static final int TK_RBRACK = 10;
		private static final int TK_SEMI = 11;
		private static final int TK_COMMA = 12;
		private static final int TK_DOT = 13;
		private static final int TK_QMARK = 14;
		private static final int TK_COLON = 15;
		private static final int TK_PLUS = 16;
		private static final int TK_MINUS = 17;
		private static final int TK_STAR = 18;
		private static final int TK_SLASH = 19;
		private static final int TK_PERCENT = 20;
		private static final int TK_INC = 21;
		private static final int TK_DEC = 22;
		private static final int TK_TILDE = 23;
		private static final int TK_BANG = 24;
		private static final int TK_AMP = 25;
		private static final int TK_PIPE = 26;
		private static final int TK_CARET = 27;
		private static final int TK_SHL = 28;
		private static final int TK_SHR = 29;
		private static final int TK_AND = 30;
		private static final int TK_OR = 31;
		private static final int TK_XOR = 32;
		private static final int TK_LT = 33;
		private static final int TK_LE = 34;
		private static final int TK_GT = 35;
		private static final int TK_GE = 36;
		private static final int TK_EQ = 37;
		private static final int TK_NE = 38;
		private static final int TK_ASSIGN = 39;
		private static final int TK_ADD_ASSIGN = 40;
		private static final int TK_SUB_ASSIGN = 41;
		private static final int TK_MUL_ASSIGN = 42;
		private static final int TK_DIV_ASSIGN = 43;
		private static final int TK_INT_ASSIGN = 44;
		private static final int TK_OTHER = 45;

		private static final int T_UNKNOWN = 0;
		private static final int T_VOID = 1;
		private static final int T_FLOAT = 2;
		private static final int T_VEC2 = 3;
		private static final int T_VEC3 = 4;
		private static final int T_VEC4 = 5;
		private static final int T_INT = 6;
		private static final int T_IVEC2 = 7;
		private static final int T_IVEC3 = 8;
		private static final int T_IVEC4 = 9;
		private static final int T_UINT = 10;
		private static final int T_UVEC2 = 11;
		private static final int T_UVEC3 = 12;
		private static final int T_UVEC4 = 13;
		private static final int T_BOOL = 14;
		private static final int T_BVEC2 = 15;
		private static final int T_BVEC3 = 16;
		private static final int T_BVEC4 = 17;
		private static final int T_MAT2 = 18;
		private static final int T_MAT2X3 = 19;
		private static final int T_MAT2X4 = 20;
		private static final int T_MAT3X2 = 21;
		private static final int T_MAT3 = 22;
		private static final int T_MAT3X4 = 23;
		private static final int T_MAT4X2 = 24;
		private static final int T_MAT4X3 = 25;
		private static final int T_MAT4 = 26;
		private static final int T_SAMP2D = 27;
		private static final int T_SAMP3D = 28;
		private static final int T_ISAMP2D = 29;
		private static final int T_ISAMP3D = 30;
		private static final int T_USAMP2D = 31;
		private static final int T_USAMP3D = 32;
		private static final int T_SHADOW2D = 33;
		private static final int T_SHADOW3D = 34;
		private static final int T_STRUCT_BASE = 100;
		private static final int T_ARRAY_BIT = 0x10000;

		private static final Map<String, Integer> BUILTIN_TYPES = new HashMap<>();
		private static final Set<String> DECL_QUALIFIERS = new HashSet<>(Arrays.asList(
			"const", "uniform", "in", "out", "inout", "flat", "smooth", "centroid", "invariant",
			"highp", "mediump", "lowp", "layout", "precise", "noperspective"));
		private static final Set<String> FLOAT_ONLY_BUILTINS = new HashSet<>(Arrays.asList(
			"radians", "degrees", "sin", "cos", "tan", "asin", "acos", "atan",
			"sinh", "cosh", "tanh", "asinh", "acosh", "atanh",
			"pow", "exp", "log", "exp2", "log2", "sqrt", "inversesqrt",
			"floor", "trunc", "round", "roundEven", "ceil", "fract", "mod",
			"step", "smoothstep", "fma", "isnan", "isinf",
			"floatBitsToInt", "floatBitsToUint",
			"packSnorm2x16", "packUnorm2x16", "packHalf2x16", "packUnorm4x8", "packSnorm4x8",
			"length", "distance", "dot", "cross", "normalize", "faceforward", "reflect", "refract",
			"dFdx", "dFdy", "fwidth", "matrixCompMult", "outerProduct", "transpose", "determinant", "inverse"));
		private static final Map<String, Integer> IRIS_DEFAULT_VARS = new HashMap<>();

		static {
			BUILTIN_TYPES.put("void", T_VOID);
			BUILTIN_TYPES.put("float", T_FLOAT);
			BUILTIN_TYPES.put("vec2", T_VEC2);
			BUILTIN_TYPES.put("vec3", T_VEC3);
			BUILTIN_TYPES.put("vec4", T_VEC4);
			BUILTIN_TYPES.put("int", T_INT);
			BUILTIN_TYPES.put("ivec2", T_IVEC2);
			BUILTIN_TYPES.put("ivec3", T_IVEC3);
			BUILTIN_TYPES.put("ivec4", T_IVEC4);
			BUILTIN_TYPES.put("uint", T_UINT);
			BUILTIN_TYPES.put("uvec2", T_UVEC2);
			BUILTIN_TYPES.put("uvec3", T_UVEC3);
			BUILTIN_TYPES.put("uvec4", T_UVEC4);
			BUILTIN_TYPES.put("bool", T_BOOL);
			BUILTIN_TYPES.put("bvec2", T_BVEC2);
			BUILTIN_TYPES.put("bvec3", T_BVEC3);
			BUILTIN_TYPES.put("bvec4", T_BVEC4);
			BUILTIN_TYPES.put("mat2", T_MAT2);
			BUILTIN_TYPES.put("mat2x2", T_MAT2);
			BUILTIN_TYPES.put("mat2x3", T_MAT2X3);
			BUILTIN_TYPES.put("mat2x4", T_MAT2X4);
			BUILTIN_TYPES.put("mat3x2", T_MAT3X2);
			BUILTIN_TYPES.put("mat3", T_MAT3);
			BUILTIN_TYPES.put("mat3x3", T_MAT3);
			BUILTIN_TYPES.put("mat3x4", T_MAT3X4);
			BUILTIN_TYPES.put("mat4x2", T_MAT4X2);
			BUILTIN_TYPES.put("mat4x3", T_MAT4X3);
			BUILTIN_TYPES.put("mat4", T_MAT4);
			BUILTIN_TYPES.put("mat4x4", T_MAT4);
			BUILTIN_TYPES.put("sampler2D", T_SAMP2D);
			BUILTIN_TYPES.put("samplerCube", T_SAMP2D);
			BUILTIN_TYPES.put("sampler3D", T_SAMP3D);
			BUILTIN_TYPES.put("sampler2DArray", T_SAMP3D);
			BUILTIN_TYPES.put("isampler2D", T_ISAMP2D);
			BUILTIN_TYPES.put("isamplerCube", T_ISAMP2D);
			BUILTIN_TYPES.put("isampler3D", T_ISAMP3D);
			BUILTIN_TYPES.put("isampler2DArray", T_ISAMP3D);
			BUILTIN_TYPES.put("usampler2D", T_USAMP2D);
			BUILTIN_TYPES.put("usamplerCube", T_USAMP2D);
			BUILTIN_TYPES.put("usampler3D", T_USAMP3D);
			BUILTIN_TYPES.put("usampler2DArray", T_USAMP3D);
			BUILTIN_TYPES.put("sampler2DShadow", T_SHADOW2D);
			BUILTIN_TYPES.put("samplerCubeShadow", T_SHADOW2D);
			BUILTIN_TYPES.put("sampler2DArrayShadow", T_SHADOW3D);

			// GLSL ES 3.00 built-in variables
			IRIS_DEFAULT_VARS.put("gl_Position", T_VEC4);
			IRIS_DEFAULT_VARS.put("gl_PointSize", T_FLOAT);
			IRIS_DEFAULT_VARS.put("gl_VertexID", T_INT);
			IRIS_DEFAULT_VARS.put("gl_InstanceID", T_INT);
			IRIS_DEFAULT_VARS.put("gl_DrawID", T_INT);
			IRIS_DEFAULT_VARS.put("gl_FragCoord", T_VEC4);
			IRIS_DEFAULT_VARS.put("gl_FrontFacing", T_BOOL);
			IRIS_DEFAULT_VARS.put("gl_PointCoord", T_VEC2);
			IRIS_DEFAULT_VARS.put("gl_FragDepth", T_FLOAT);

			// Known Iris integer uniforms (explicit shader declarations always override these)
			IRIS_DEFAULT_VARS.put("worldTime", T_INT);
			IRIS_DEFAULT_VARS.put("worldDay", T_INT);
			IRIS_DEFAULT_VARS.put("frameCounter", T_INT);
			IRIS_DEFAULT_VARS.put("moonPhase", T_INT);
			IRIS_DEFAULT_VARS.put("biome", T_INT);
			IRIS_DEFAULT_VARS.put("biome_category", T_INT);
			IRIS_DEFAULT_VARS.put("biome_precipitation", T_INT);
			IRIS_DEFAULT_VARS.put("isEyeInWater", T_INT);
			IRIS_DEFAULT_VARS.put("entityId", T_INT);
			IRIS_DEFAULT_VARS.put("blockEntityId", T_INT);
			IRIS_DEFAULT_VARS.put("heldItemId", T_INT);
			IRIS_DEFAULT_VARS.put("heldItemId2", T_INT);
			IRIS_DEFAULT_VARS.put("heldBlockLightValue", T_INT);
			IRIS_DEFAULT_VARS.put("heldBlockLightValue2", T_INT);
			IRIS_DEFAULT_VARS.put("hideGUI", T_INT);
			IRIS_DEFAULT_VARS.put("is_invisible", T_INT);
			IRIS_DEFAULT_VARS.put("is_burning", T_INT);
			IRIS_DEFAULT_VARS.put("is_on_ground", T_INT);
			IRIS_DEFAULT_VARS.put("is_sprinting", T_INT);
			IRIS_DEFAULT_VARS.put("is_sneaking", T_INT);
			IRIS_DEFAULT_VARS.put("is_hurt", T_INT);
			IRIS_DEFAULT_VARS.put("is_wet", T_INT);
			IRIS_DEFAULT_VARS.put("currentRenderedItemId", T_INT);
			IRIS_DEFAULT_VARS.put("renderStage", T_INT);
			IRIS_DEFAULT_VARS.put("shadowMapResolution", T_INT);
			IRIS_DEFAULT_VARS.put("noiseTextureResolution", T_INT);
			IRIS_DEFAULT_VARS.put("atlasSize", T_IVEC2);
			IRIS_DEFAULT_VARS.put("eyeBrightness", T_IVEC2);
			IRIS_DEFAULT_VARS.put("eyeBrightnessSmooth", T_IVEC2);
			IRIS_DEFAULT_VARS.put("terrainTextureSize", T_IVEC2);
		}

		private static final class StructDef {
			final Map<String, Integer> fields = new HashMap<>();
			final List<Integer> fieldOrder = new ArrayList<>();
		}

		private static final class FuncSig {
			final int returnType;
			final int[] paramTypes;
			final boolean[] paramIsOut;

			FuncSig(final int returnType, final int[] paramTypes, final boolean[] paramIsOut) {
				this.returnType = returnType;
				this.paramTypes = paramTypes;
				this.paramIsOut = paramIsOut;
			}
		}

		private static final class Insert implements Comparable<Insert> {
			final int pos;
			final boolean isClose;
			final int seq;
			final String text;

			Insert(final int pos, final boolean isClose, final int seq, final String text) {
				this.pos = pos;
				this.isClose = isClose;
				this.seq = seq;
				this.text = text;
			}

			@Override
			public int compareTo(final Insert o) {
				if (this.pos != o.pos) {
					return Integer.compare(this.pos, o.pos);
				}
				if (this.isClose != o.isClose) {
					return this.isClose ? -1 : 1;
				}
				return this.isClose ? Integer.compare(this.seq, o.seq) : Integer.compare(o.seq, this.seq);
			}
		}

		private final String mainSrc;
		private final String declsSrc;
		private final String polyfillsSrc;

		// Current lexed buffer state
		private String src;
		private int[] kinds;
		private int[] starts;
		private int[] ends;
		private int count;
		private int pos;
		private boolean recordEdits;

		// Symbol tables
		private final List<Map<String, Integer>> scopes = new ArrayList<>();
		private final Map<String, Integer> structIds = new HashMap<>();
		private final List<StructDef> structDefs = new ArrayList<>();
		private final Map<String, List<FuncSig>> userFuncs = new HashMap<>();

		// Expression return registers (zero-alloc)
		private int rType;
		private int rStart;
		private int rEnd;
		private boolean rPlainInt;
		private boolean rParenWrapped;
		private int currentReturnType = T_UNKNOWN;

		// Recorded point insertions into mainSrc
		private final List<Insert> inserts = new ArrayList<>();
		private int nextSeq = 1;

		IntFloatCoercer(final String mainSrc, final String declsSrc, final String polyfillsSrc) {
			this.mainSrc = mainSrc;
			this.declsSrc = declsSrc;
			this.polyfillsSrc = polyfillsSrc;
			// Scope 0: built-ins / Iris defaults; Scope 1: shader global declarations
			this.scopes.add(IRIS_DEFAULT_VARS);
			this.scopes.add(new HashMap<>());
		}

		String run() {
			this.recordEdits = false;
			if (this.declsSrc != null && !this.declsSrc.isEmpty()) {
				lex(this.declsSrc);
				scanTopLevelSignatures();
			}
			if (this.polyfillsSrc != null && !this.polyfillsSrc.isEmpty()) {
				lex(this.polyfillsSrc);
				scanTopLevelSignatures();
			}
			lex(this.mainSrc);
			scanTopLevelSignatures();

			this.pos = 0;
			this.recordEdits = true;
			parseTopLevel();
			if (this.inserts.isEmpty()) {
				return this.mainSrc;
			}
			this.inserts.sort(null);
			StringBuilder out = new StringBuilder(this.mainSrc.length() + this.inserts.size() * 8);
			int prev = 0;
			for (int i = 0; i < this.inserts.size(); i++) {
				Insert ins = this.inserts.get(i);
				if (ins.pos > prev) {
					out.append(this.mainSrc, prev, ins.pos);
					prev = ins.pos;
				}
				out.append(ins.text);
			}
			out.append(this.mainSrc, prev, this.mainSrc.length());
			return out.toString();
		}

		private void lex(final String s) {
			this.src = s;
			int n = s.length();
			int cap = Math.max(64, n / 3 + 16);
			int[] k = new int[cap];
			int[] st = new int[cap];
			int[] en = new int[cap];
			int c = 0;
			int i = 0;
			while (i < n) {
				char ch = s.charAt(i);
				if (ch <= ' ') {
					i++;
					continue;
				}
				if (ch == '#') {
					while (i < n && s.charAt(i) != '\n') {
						i++;
					}
					continue;
				}
				if (ch == '/' && i + 1 < n) {
					char nx = s.charAt(i + 1);
					if (nx == '/') {
						i += 2;
						while (i < n && s.charAt(i) != '\n') {
							i++;
						}
						continue;
					}
					if (nx == '*') {
						i += 2;
						while (i + 1 < n && !(s.charAt(i) == '*' && s.charAt(i + 1) == '/')) {
							i++;
						}
						i = Math.min(n, i + 2);
						continue;
					}
				}
				if (c + 1 >= cap) {
					cap = cap * 2;
					k = Arrays.copyOf(k, cap);
					st = Arrays.copyOf(st, cap);
					en = Arrays.copyOf(en, cap);
				}
				int tokStart = i;
				int kind;
				if (isIdentStartChar(ch)) {
					i++;
					while (i < n && isIdentPartChar(s.charAt(i))) {
						i++;
					}
					kind = TK_IDENT;
				} else if ((ch >= '0' && ch <= '9') || (ch == '.' && i + 1 < n && s.charAt(i + 1) >= '0' && s.charAt(i + 1) <= '9')) {
					if (ch == '0' && i + 1 < n && (s.charAt(i + 1) == 'x' || s.charAt(i + 1) == 'X')) {
						i += 2;
						while (i < n && isHexDigit(s.charAt(i))) {
							i++;
						}
						if (i < n && (s.charAt(i) == 'u' || s.charAt(i) == 'U')) {
							i++;
							kind = TK_UINT;
						} else {
							kind = TK_INT;
						}
					} else {
						boolean isFloat = ch == '.';
						if (isFloat) {
							i++;
						}
						while (i < n && s.charAt(i) >= '0' && s.charAt(i) <= '9') {
							i++;
						}
						if (!isFloat && i < n && s.charAt(i) == '.') {
							isFloat = true;
							i++;
							while (i < n && s.charAt(i) >= '0' && s.charAt(i) <= '9') {
								i++;
							}
						}
						if (i < n && (s.charAt(i) == 'e' || s.charAt(i) == 'E')) {
							isFloat = true;
							i++;
							if (i < n && (s.charAt(i) == '+' || s.charAt(i) == '-')) {
								i++;
							}
							while (i < n && s.charAt(i) >= '0' && s.charAt(i) <= '9') {
								i++;
							}
						}
						if (i < n && (s.charAt(i) == 'f' || s.charAt(i) == 'F')) {
							isFloat = true;
							i++;
						} else if (!isFloat && i < n && (s.charAt(i) == 'u' || s.charAt(i) == 'U')) {
							i++;
							kind = TK_UINT;
							k[c] = kind;
							st[c] = tokStart;
							en[c] = i;
							c++;
							continue;
						}
						kind = isFloat ? TK_FLOAT : TK_INT;
					}
				} else {
					char nx = i + 1 < n ? s.charAt(i + 1) : 0;
					char nx2 = i + 2 < n ? s.charAt(i + 2) : 0;
					i++;
					switch (ch) {
						case '(': kind = TK_LPAREN; break;
						case ')': kind = TK_RPAREN; break;
						case '{': kind = TK_LBRACE; break;
						case '}': kind = TK_RBRACE; break;
						case '[': kind = TK_LBRACK; break;
						case ']': kind = TK_RBRACK; break;
						case ';': kind = TK_SEMI; break;
						case ',': kind = TK_COMMA; break;
						case '.': kind = TK_DOT; break;
						case '?': kind = TK_QMARK; break;
						case ':': kind = TK_COLON; break;
						case '~': kind = TK_TILDE; break;
						case '+':
							if (nx == '+') { i++; kind = TK_INC; }
							else if (nx == '=') { i++; kind = TK_ADD_ASSIGN; }
							else { kind = TK_PLUS; }
							break;
						case '-':
							if (nx == '-') { i++; kind = TK_DEC; }
							else if (nx == '=') { i++; kind = TK_SUB_ASSIGN; }
							else { kind = TK_MINUS; }
							break;
						case '*':
							if (nx == '=') { i++; kind = TK_MUL_ASSIGN; }
							else { kind = TK_STAR; }
							break;
						case '/':
							if (nx == '=') { i++; kind = TK_DIV_ASSIGN; }
							else { kind = TK_SLASH; }
							break;
						case '%':
							if (nx == '=') { i++; kind = TK_INT_ASSIGN; }
							else { kind = TK_PERCENT; }
							break;
						case '!':
							if (nx == '=') { i++; kind = TK_NE; }
							else { kind = TK_BANG; }
							break;
						case '=':
							if (nx == '=') { i++; kind = TK_EQ; }
							else { kind = TK_ASSIGN; }
							break;
						case '&':
							if (nx == '&') { i++; kind = TK_AND; }
							else if (nx == '=') { i++; kind = TK_INT_ASSIGN; }
							else { kind = TK_AMP; }
							break;
						case '|':
							if (nx == '|') { i++; kind = TK_OR; }
							else if (nx == '=') { i++; kind = TK_INT_ASSIGN; }
							else { kind = TK_PIPE; }
							break;
						case '^':
							if (nx == '^') { i++; kind = TK_XOR; }
							else if (nx == '=') { i++; kind = TK_INT_ASSIGN; }
							else { kind = TK_CARET; }
							break;
						case '<':
							if (nx == '<') {
								i++;
								if (nx2 == '=') { i++; kind = TK_INT_ASSIGN; }
								else { kind = TK_SHL; }
							} else if (nx == '=') { i++; kind = TK_LE; }
							else { kind = TK_LT; }
							break;
						case '>':
							if (nx == '>') {
								i++;
								if (nx2 == '=') { i++; kind = TK_INT_ASSIGN; }
								else { kind = TK_SHR; }
							} else if (nx == '=') { i++; kind = TK_GE; }
							else { kind = TK_GT; }
							break;
						default:
							kind = TK_OTHER;
							break;
					}
				}
				k[c] = kind;
				st[c] = tokStart;
				en[c] = i;
				c++;
			}
			k[c] = TK_EOF;
			st[c] = n;
			en[c] = n;
			this.kinds = k;
			this.starts = st;
			this.ends = en;
			this.count = c;
			this.pos = 0;
		}

		private static boolean isHexDigit(final char c) {
			return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F');
		}

		private int peek() {
			return this.pos < this.count ? this.kinds[this.pos] : TK_EOF;
		}

		private int peekAt(final int idx) {
			return idx < this.count ? this.kinds[idx] : TK_EOF;
		}

		private String textAt(final int idx) {
			return idx < this.count ? this.src.substring(this.starts[idx], this.ends[idx]) : "";
		}

		private boolean identEquals(final int idx, final String kw) {
			if (idx >= this.count || this.kinds[idx] != TK_IDENT) {
				return false;
			}
			int st = this.starts[idx];
			int len = this.ends[idx] - st;
			return len == kw.length() && this.src.regionMatches(st, kw, 0, len);
		}

		private int lookupType(final String name) {
			Integer bt = BUILTIN_TYPES.get(name);
			if (bt != null) {
				return bt;
			}
			Integer sid = this.structIds.get(name);
			return sid != null ? sid : T_UNKNOWN;
		}

		private void defineVar(final String name, final int type) {
			if (type != T_UNKNOWN) {
				this.scopes.get(this.scopes.size() - 1).put(name, type);
			}
		}

		private int lookupVar(final String name) {
			for (int i = this.scopes.size() - 1; i >= 0; i--) {
				Integer t = this.scopes.get(i).get(name);
				if (t != null) {
					return t;
				}
			}
			return T_UNKNOWN;
		}

		private void pushScope() {
			this.scopes.add(new HashMap<>());
		}

		private void popScope() {
			if (this.scopes.size() > 2) {
				this.scopes.remove(this.scopes.size() - 1);
			}
		}

		private void skipBalanced(final int openKind, final int closeKind) {
			if (peek() != openKind) {
				return;
			}
			int depth = 0;
			while (this.pos < this.count) {
				int k = this.kinds[this.pos++];
				if (k == openKind) {
					depth++;
				} else if (k == closeKind && --depth == 0) {
					return;
				}
			}
		}

		private void skipQualifiers() {
			while (this.pos < this.count && this.kinds[this.pos] == TK_IDENT) {
				String w = textAt(this.pos);
				if (w.equals("layout")) {
					this.pos++;
					if (peek() == TK_LPAREN) {
						skipBalanced(TK_LPAREN, TK_RPAREN);
					}
				} else if (DECL_QUALIFIERS.contains(w)) {
					this.pos++;
				} else {
					break;
				}
			}
		}

		/** Pass 1: collect structs, uniform blocks, global variables, and function signatures. */
		private void scanTopLevelSignatures() {
			this.pos = 0;
			while (this.pos < this.count) {
				int saved = this.pos;
				if (peek() == TK_SEMI) {
					this.pos++;
					continue;
				}
				if (identEquals(this.pos, "precision")) {
					skipToSemi();
					continue;
				}
				if (identEquals(this.pos, "struct")) {
					parseStructDecl(false);
					continue;
				}
				skipQualifiers();
				if (peek() == TK_SEMI) {
					this.pos++;
					continue;
				}
				if (identEquals(this.pos, "struct")) {
					parseStructDecl(false);
					continue;
				}
				if (peek() == TK_IDENT) {
					// Uniform / interface block: `BlockName { ... } [inst];`
					if (peekAt(this.pos + 1) == TK_LBRACE) {
						parseInterfaceBlockDecl();
						continue;
					}
					int baseType = lookupType(textAt(this.pos));
					if (baseType != T_UNKNOWN) {
						this.pos++;
						boolean typeArr = false;
						while (peek() == TK_LBRACK) {
							typeArr = true;
							skipBalanced(TK_LBRACK, TK_RBRACK);
						}
						if (peek() == TK_IDENT) {
							String name = textAt(this.pos);
							this.pos++;
							if (peek() == TK_LPAREN) {
								FuncSig sig = parseFuncParams(baseType, false);
								registerFunc(name, sig);
								if (peek() == TK_LBRACE) {
									skipBalanced(TK_LBRACE, TK_RBRACE);
								} else if (peek() == TK_SEMI) {
									this.pos++;
								}
								continue;
							}
							// Global variable declaration list
							int varType = baseType | (typeArr ? T_ARRAY_BIT : 0);
							while (true) {
								int thisType = varType;
								while (peek() == TK_LBRACK) {
									thisType |= T_ARRAY_BIT;
									skipBalanced(TK_LBRACK, TK_RBRACK);
								}
								defineVar(name, thisType);
								if (peek() == TK_ASSIGN) {
									this.pos++;
									skipInitExpr();
								}
								if (peek() == TK_COMMA) {
									this.pos++;
									if (peek() == TK_IDENT) {
										name = textAt(this.pos++);
										continue;
									}
								}
								break;
							}
							if (peek() == TK_SEMI) {
								this.pos++;
							}
							continue;
						}
					}
				}
				if (this.pos == saved) {
					if (peek() == TK_LBRACE) {
						skipBalanced(TK_LBRACE, TK_RBRACE);
					} else {
						this.pos++;
					}
				}
			}
		}

		private void registerFunc(final String name, final FuncSig sig) {
			List<FuncSig> list = this.userFuncs.get(name);
			if (list == null) {
				list = new ArrayList<>(2);
				this.userFuncs.put(name, list);
			}
			// Deduplicate prototype + definition
			for (int i = 0; i < list.size(); i++) {
				FuncSig ex = list.get(i);
				if (ex.returnType == sig.returnType && Arrays.equals(ex.paramTypes, sig.paramTypes)
					&& Arrays.equals(ex.paramIsOut, sig.paramIsOut)) {
					return;
				}
			}
			list.add(sig);
		}

		private void parseStructDecl(final boolean parseInits) {
			this.pos++; // skip 'struct'
			String structName = null;
			if (peek() == TK_IDENT) {
				structName = textAt(this.pos++);
			}
			StructDef def = new StructDef();
			if (peek() == TK_LBRACE) {
				this.pos++;
				while (this.pos < this.count && peek() != TK_RBRACE) {
					int before = this.pos;
					skipQualifiers();
					int ft = peek() == TK_IDENT ? lookupType(textAt(this.pos)) : T_UNKNOWN;
					if (ft != T_UNKNOWN) {
						this.pos++;
						boolean typeArr = false;
						while (peek() == TK_LBRACK) {
							typeArr = true;
							skipBalanced(TK_LBRACK, TK_RBRACK);
						}
						while (peek() == TK_IDENT) {
							String fname = textAt(this.pos++);
							int thisFt = ft | (typeArr ? T_ARRAY_BIT : 0);
							while (peek() == TK_LBRACK) {
								thisFt |= T_ARRAY_BIT;
								skipBalanced(TK_LBRACK, TK_RBRACK);
							}
							def.fields.put(fname, thisFt);
							def.fieldOrder.add(thisFt);
							if (peek() == TK_COMMA) {
								this.pos++;
							} else {
								break;
							}
						}
					}
					if (peek() == TK_SEMI) {
						this.pos++;
					} else if (this.pos == before) {
						this.pos++;
					}
				}
				if (peek() == TK_RBRACE) {
					this.pos++;
				}
			}
			int structType = T_UNKNOWN;
			if (structName != null) {
				Integer existing = this.structIds.get(structName);
				if (existing != null) {
					structType = existing;
					this.structDefs.set(existing - T_STRUCT_BASE, def);
				} else {
					structType = T_STRUCT_BASE + this.structDefs.size();
					this.structDefs.add(def);
					this.structIds.put(structName, structType);
				}
			}
			// Optional inline variable declarations after struct `{ ... } varName;`
			if (structType != T_UNKNOWN && peek() == TK_IDENT) {
				parseVarDeclList(structType, false, parseInits);
			} else if (peek() == TK_SEMI) {
				this.pos++;
			}
		}

		private void parseInterfaceBlockDecl() {
			String blockName = textAt(this.pos++);
			StructDef def = new StructDef();
			if (peek() == TK_LBRACE) {
				this.pos++;
				while (this.pos < this.count && peek() != TK_RBRACE) {
					int before = this.pos;
					skipQualifiers();
					int ft = peek() == TK_IDENT ? lookupType(textAt(this.pos)) : T_UNKNOWN;
					if (ft != T_UNKNOWN) {
						this.pos++;
						boolean typeArr = false;
						while (peek() == TK_LBRACK) {
							typeArr = true;
							skipBalanced(TK_LBRACK, TK_RBRACK);
						}
						while (peek() == TK_IDENT) {
							String fname = textAt(this.pos++);
							int thisFt = ft | (typeArr ? T_ARRAY_BIT : 0);
							while (peek() == TK_LBRACK) {
								thisFt |= T_ARRAY_BIT;
								skipBalanced(TK_LBRACK, TK_RBRACK);
							}
							def.fields.put(fname, thisFt);
							def.fieldOrder.add(thisFt);
							if (peek() == TK_COMMA) {
								this.pos++;
							} else {
								break;
							}
						}
					}
					if (peek() == TK_SEMI) {
						this.pos++;
					} else if (this.pos == before) {
						this.pos++;
					}
				}
				if (peek() == TK_RBRACE) {
					this.pos++;
				}
			}
			if (peek() == TK_IDENT) {
				String instName = textAt(this.pos++);
				int blockType = T_STRUCT_BASE + this.structDefs.size();
				this.structDefs.add(def);
				this.structIds.put(blockName, blockType);
				int instType = blockType;
				while (peek() == TK_LBRACK) {
					instType |= T_ARRAY_BIT;
					skipBalanced(TK_LBRACK, TK_RBRACK);
				}
				defineVar(instName, instType);
			} else {
				for (Map.Entry<String, Integer> e : def.fields.entrySet()) {
					defineVar(e.getKey(), e.getValue());
				}
			}
			if (peek() == TK_SEMI) {
				this.pos++;
			}
		}

		private FuncSig parseFuncParams(final int returnType, final boolean bindToScope) {
			this.pos++; // skip '('
			List<Integer> types = new ArrayList<>();
			List<Boolean> outs = new ArrayList<>();
			while (this.pos < this.count && peek() != TK_RPAREN) {
				int before = this.pos;
				boolean isOut = false;
				while (this.pos < this.count && this.kinds[this.pos] == TK_IDENT) {
					String w = textAt(this.pos);
					if (w.equals("out") || w.equals("inout")) {
						isOut = true;
						this.pos++;
					} else if (w.equals("layout")) {
						this.pos++;
						if (peek() == TK_LPAREN) {
							skipBalanced(TK_LPAREN, TK_RPAREN);
						}
					} else if (DECL_QUALIFIERS.contains(w)) {
						this.pos++;
					} else {
						break;
					}
				}
				if (identEquals(this.pos, "void") && peekAt(this.pos + 1) == TK_RPAREN) {
					this.pos++;
					break;
				}
				int pt = peek() == TK_IDENT ? lookupType(textAt(this.pos++)) : T_UNKNOWN;
				boolean arr = false;
				while (peek() == TK_LBRACK) {
					arr = true;
					skipBalanced(TK_LBRACK, TK_RBRACK);
				}
				String pname = null;
				if (peek() == TK_IDENT) {
					pname = textAt(this.pos++);
					while (peek() == TK_LBRACK) {
						arr = true;
						skipBalanced(TK_LBRACK, TK_RBRACK);
					}
				}
				int fullType = pt == T_UNKNOWN ? T_UNKNOWN : (pt | (arr ? T_ARRAY_BIT : 0));
				types.add(fullType);
				outs.add(isOut);
				if (bindToScope && pname != null) {
					defineVar(pname, fullType);
				}
				if (peek() == TK_COMMA) {
					this.pos++;
				} else if (this.pos == before) {
					this.pos++;
				}
			}
			if (peek() == TK_RPAREN) {
				this.pos++;
			}
			int[] ptArr = new int[types.size()];
			boolean[] outArr = new boolean[outs.size()];
			for (int i = 0; i < ptArr.length; i++) {
				ptArr[i] = types.get(i);
				outArr[i] = outs.get(i);
			}
			return new FuncSig(returnType, ptArr, outArr);
		}

		private void skipToSemi() {
			while (this.pos < this.count) {
				int k = this.kinds[this.pos++];
				if (k == TK_SEMI) {
					return;
				}
			}
		}

		private void skipInitExpr() {
			int depth = 0;
			while (this.pos < this.count) {
				int k = this.kinds[this.pos];
				if (k == TK_LPAREN || k == TK_LBRACK || k == TK_LBRACE) {
					depth++;
					this.pos++;
				} else if (k == TK_RPAREN || k == TK_RBRACK || k == TK_RBRACE) {
					if (depth == 0) {
						return;
					}
					depth--;
					this.pos++;
				} else if (depth == 0 && (k == TK_COMMA || k == TK_SEMI)) {
					return;
				} else {
					this.pos++;
				}
			}
		}

		/** Pass 2: walk global declarations and function bodies, emitting conservative coercions. */
		private void parseTopLevel() {
			while (this.pos < this.count) {
				int saved = this.pos;
				if (peek() == TK_SEMI) {
					this.pos++;
					continue;
				}
				if (identEquals(this.pos, "precision")) {
					skipToSemi();
					continue;
				}
				if (identEquals(this.pos, "struct")) {
					parseStructDecl(true);
					continue;
				}
				skipQualifiers();
				if (peek() == TK_SEMI) {
					this.pos++;
					continue;
				}
				if (identEquals(this.pos, "struct")) {
					parseStructDecl(true);
					continue;
				}
				if (peek() == TK_IDENT) {
					if (peekAt(this.pos + 1) == TK_LBRACE) {
						parseInterfaceBlockDecl();
						continue;
					}
					int baseType = lookupType(textAt(this.pos));
					if (baseType != T_UNKNOWN) {
						this.pos++;
						boolean typeArr = false;
						while (peek() == TK_LBRACK) {
							typeArr = true;
							skipBalanced(TK_LBRACK, TK_RBRACK);
						}
						if (peek() == TK_IDENT && peekAt(this.pos + 1) == TK_LPAREN) {
							this.pos++; // skip function name
							pushScope();
							parseFuncParams(baseType, true);
							if (peek() == TK_LBRACE) {
								int prevRet = this.currentReturnType;
								this.currentReturnType = baseType | (typeArr ? T_ARRAY_BIT : 0);
								parseBlock(false);
								this.currentReturnType = prevRet;
							} else if (peek() == TK_SEMI) {
								this.pos++;
							}
							popScope();
							continue;
						}
						if (peek() == TK_IDENT) {
							parseVarDeclList(baseType, typeArr, true);
							continue;
						}
					}
				}
				if (this.pos == saved) {
					if (peek() == TK_LBRACE) {
						parseBlock(true);
					} else {
						this.pos++;
					}
				}
			}
		}

		private void parseVarDeclList(final int baseType, final boolean typeArr, final boolean parseInits) {
			while (this.pos < this.count) {
				if (peek() != TK_IDENT) {
					break;
				}
				String name = textAt(this.pos++);
				int varType = baseType | (typeArr ? T_ARRAY_BIT : 0);
				while (peek() == TK_LBRACK) {
					varType |= T_ARRAY_BIT;
					skipBalanced(TK_LBRACK, TK_RBRACK);
				}
				defineVar(name, varType);
				if (peek() == TK_ASSIGN) {
					this.pos++;
					if (parseInits) {
						int rt = parseAssignExpr();
						if (isFloatLike(varType) && isSignedInt(rt) && toFloatType(rt) == varType) {
							coerceExpr(varType, rt, this.rStart, this.rEnd, this.rPlainInt, this.rParenWrapped);
						}
					} else {
						skipInitExpr();
					}
				}
				if (peek() == TK_COMMA) {
					this.pos++;
				} else {
					break;
				}
			}
			if (peek() == TK_SEMI) {
				this.pos++;
			}
		}

		private void parseBlock(final boolean newScope) {
			if (peek() != TK_LBRACE) {
				return;
			}
			this.pos++;
			if (newScope) {
				pushScope();
			}
			while (this.pos < this.count && peek() != TK_RBRACE) {
				int before = this.pos;
				parseStatement();
				if (this.pos == before) {
					this.pos++;
				}
			}
			if (peek() == TK_RBRACE) {
				this.pos++;
			}
			if (newScope) {
				popScope();
			}
		}

		private void parseStatement() {
			int k = peek();
			if (k == TK_EOF || k == TK_RBRACE) {
				return;
			}
			if (k == TK_SEMI) {
				this.pos++;
				return;
			}
			if (k == TK_LBRACE) {
				parseBlock(true);
				return;
			}
			if (k == TK_IDENT) {
				String kw = textAt(this.pos);
				switch (kw) {
					case "if":
						this.pos++;
						if (peek() == TK_LPAREN) {
							this.pos++;
							parseExpr();
							if (peek() == TK_RPAREN) {
								this.pos++;
							}
						}
						parseStatement();
						if (identEquals(this.pos, "else")) {
							this.pos++;
							parseStatement();
						}
						return;
					case "for":
						this.pos++;
						pushScope();
						if (peek() == TK_LPAREN) {
							this.pos++;
							if (peek() == TK_SEMI) {
								this.pos++;
							} else if (isLocalDeclStart()) {
								parseLocalDecl();
							} else {
								parseExpr();
								if (peek() == TK_SEMI) {
									this.pos++;
								}
							}
							if (peek() != TK_SEMI && peek() != TK_RPAREN) {
								parseExpr();
							}
							if (peek() == TK_SEMI) {
								this.pos++;
							}
							if (peek() != TK_RPAREN) {
								parseExpr();
							}
							if (peek() == TK_RPAREN) {
								this.pos++;
							}
						}
						parseStatement();
						popScope();
						return;
					case "while":
						this.pos++;
						if (peek() == TK_LPAREN) {
							this.pos++;
							parseExpr();
							if (peek() == TK_RPAREN) {
								this.pos++;
							}
						}
						parseStatement();
						return;
					case "do":
						this.pos++;
						parseStatement();
						if (identEquals(this.pos, "while")) {
							this.pos++;
							if (peek() == TK_LPAREN) {
								this.pos++;
								parseExpr();
								if (peek() == TK_RPAREN) {
									this.pos++;
								}
							}
						}
						if (peek() == TK_SEMI) {
							this.pos++;
						}
						return;
					case "switch":
						this.pos++;
						if (peek() == TK_LPAREN) {
							this.pos++;
							parseExpr();
							if (peek() == TK_RPAREN) {
								this.pos++;
							}
						}
						parseBlock(true);
						return;
					case "case":
						this.pos++;
						parseAssignExpr();
						if (peek() == TK_COLON) {
							this.pos++;
						}
						return;
					case "default":
						this.pos++;
						if (peek() == TK_COLON) {
							this.pos++;
						}
						return;
					case "return":
						this.pos++;
						if (peek() != TK_SEMI) {
							int rt = parseExpr();
							if (isFloatLike(this.currentReturnType) && isSignedInt(rt)
								&& toFloatType(rt) == this.currentReturnType) {
								coerceExpr(this.currentReturnType, rt, this.rStart, this.rEnd, this.rPlainInt, this.rParenWrapped);
							}
						}
						if (peek() == TK_SEMI) {
							this.pos++;
						}
						return;
					case "break":
					case "continue":
					case "discard":
						this.pos++;
						if (peek() == TK_SEMI) {
							this.pos++;
						}
						return;
					case "struct":
						parseStructDecl(true);
						return;
					default:
						break;
				}
				if (isLocalDeclStart()) {
					parseLocalDecl();
					return;
				}
			}
			parseExpr();
			if (peek() == TK_SEMI) {
				this.pos++;
			}
		}

		private boolean isLocalDeclStart() {
			int i = this.pos;
			boolean sawQual = false;
			while (i < this.count && this.kinds[i] == TK_IDENT) {
				String w = textAt(i);
				if (w.equals("layout")) {
					return true;
				}
				if (DECL_QUALIFIERS.contains(w)) {
					sawQual = true;
					i++;
				} else {
					break;
				}
			}
			if (i >= this.count || this.kinds[i] != TK_IDENT) {
				return false;
			}
			int baseType = lookupType(textAt(i));
			if (baseType == T_UNKNOWN || baseType == T_VOID) {
				return false;
			}
			i++;
			while (i < this.count && this.kinds[i] == TK_LBRACK) {
				int depth = 0;
				while (i < this.count) {
					int k = this.kinds[i++];
					if (k == TK_LBRACK) {
						depth++;
					} else if (k == TK_RBRACK && --depth == 0) {
						break;
					}
				}
			}
			return i < this.count && this.kinds[i] == TK_IDENT && (sawQual || peekAt(i) == TK_IDENT);
		}

		private void parseLocalDecl() {
			skipQualifiers();
			if (peek() != TK_IDENT) {
				return;
			}
			int baseType = lookupType(textAt(this.pos++));
			boolean typeArr = false;
			while (peek() == TK_LBRACK) {
				typeArr = true;
				skipBalanced(TK_LBRACK, TK_RBRACK);
			}
			parseVarDeclList(baseType, typeArr, true);
		}

		private int parseExpr() {
			int t = parseAssignExpr();
			while (peek() == TK_COMMA) {
				int st = this.rStart;
				this.pos++;
				t = parseAssignExpr();
				this.rStart = st;
				this.rPlainInt = false;
				this.rParenWrapped = false;
			}
			return t;
		}

		private int parseAssignExpr() {
			int lt = parseTernary();
			int k = peek();
			if (k >= TK_ASSIGN && k <= TK_INT_ASSIGN) {
				int ls = this.rStart;
				this.pos++;
				int rt = parseAssignExpr();
				if (k == TK_ASSIGN) {
					if (isFloatLike(lt) && isSignedInt(rt) && toFloatType(rt) == lt) {
						coerceExpr(lt, rt, this.rStart, this.rEnd, this.rPlainInt, this.rParenWrapped);
					}
				} else if (k >= TK_ADD_ASSIGN && k <= TK_DIV_ASSIGN) {
					if (isFloatLike(lt) && isSignedInt(rt)) {
						int target = toFloatType(rt);
						if (rt == T_INT || target == lt) {
							coerceExpr(target, rt, this.rStart, this.rEnd, this.rPlainInt, this.rParenWrapped);
						}
					}
				}
				this.rType = lt;
				this.rStart = ls;
				this.rPlainInt = false;
				this.rParenWrapped = false;
				return lt;
			}
			return lt;
		}

		private int parseTernary() {
			int ct = parseLogicalOr();
			if (peek() == TK_QMARK) {
				int ls = this.rStart;
				this.pos++;
				int at = parseExpr();
				int as = this.rStart;
				int ae = this.rEnd;
				boolean api = this.rPlainInt;
				boolean apw = this.rParenWrapped;
				if (peek() == TK_COLON) {
					this.pos++;
				}
				int bt = parseTernary();
				int res;
				if (isFloatLike(at) && isSignedInt(bt) && toFloatType(bt) == at) {
					coerceExpr(at, bt, this.rStart, this.rEnd, this.rPlainInt, this.rParenWrapped);
					res = at;
				} else if (isSignedInt(at) && isFloatLike(bt) && toFloatType(at) == bt) {
					coerceExpr(bt, at, as, ae, api, apw);
					res = bt;
				} else {
					res = at != T_UNKNOWN ? at : bt;
				}
				this.rType = res;
				this.rStart = ls;
				this.rPlainInt = false;
				this.rParenWrapped = false;
				return res;
			}
			return ct;
		}

		private int parseLogicalOr() {
			int lt = parseLogicalXor();
			while (peek() == TK_OR) {
				int ls = this.rStart;
				this.pos++;
				parseLogicalXor();
				lt = T_BOOL;
				this.rType = T_BOOL;
				this.rStart = ls;
				this.rPlainInt = false;
				this.rParenWrapped = false;
			}
			return lt;
		}

		private int parseLogicalXor() {
			int lt = parseLogicalAnd();
			while (peek() == TK_XOR) {
				int ls = this.rStart;
				this.pos++;
				parseLogicalAnd();
				lt = T_BOOL;
				this.rType = T_BOOL;
				this.rStart = ls;
				this.rPlainInt = false;
				this.rParenWrapped = false;
			}
			return lt;
		}

		private int parseLogicalAnd() {
			int lt = parseBitOr();
			while (peek() == TK_AND) {
				int ls = this.rStart;
				this.pos++;
				parseBitOr();
				lt = T_BOOL;
				this.rType = T_BOOL;
				this.rStart = ls;
				this.rPlainInt = false;
				this.rParenWrapped = false;
			}
			return lt;
		}

		private int parseBitOr() {
			int lt = parseBitXor();
			while (peek() == TK_PIPE) {
				int ls = this.rStart;
				this.pos++;
				int rt = parseBitXor();
				lt = combineIntTypes(lt, rt);
				this.rType = lt;
				this.rStart = ls;
				this.rPlainInt = false;
				this.rParenWrapped = false;
			}
			return lt;
		}

		private int parseBitXor() {
			int lt = parseBitAnd();
			while (peek() == TK_CARET) {
				int ls = this.rStart;
				this.pos++;
				int rt = parseBitAnd();
				lt = combineIntTypes(lt, rt);
				this.rType = lt;
				this.rStart = ls;
				this.rPlainInt = false;
				this.rParenWrapped = false;
			}
			return lt;
		}

		private int parseBitAnd() {
			int lt = parseEquality();
			while (peek() == TK_AMP) {
				int ls = this.rStart;
				this.pos++;
				int rt = parseEquality();
				lt = combineIntTypes(lt, rt);
				this.rType = lt;
				this.rStart = ls;
				this.rPlainInt = false;
				this.rParenWrapped = false;
			}
			return lt;
		}

		private int parseEquality() {
			int lt = parseRelational();
			while (peek() == TK_EQ || peek() == TK_NE) {
				int ls = this.rStart;
				int le = this.rEnd;
				boolean lpi = this.rPlainInt;
				boolean lpw = this.rParenWrapped;
				this.pos++;
				int rt = parseRelational();
				if (isFloatVecOrScalar(lt) && isSignedInt(rt) && toFloatType(rt) == lt) {
					coerceExpr(lt, rt, this.rStart, this.rEnd, this.rPlainInt, this.rParenWrapped);
				} else if (isSignedInt(lt) && isFloatVecOrScalar(rt) && toFloatType(lt) == rt) {
					coerceExpr(rt, lt, ls, le, lpi, lpw);
				}
				lt = T_BOOL;
				this.rType = T_BOOL;
				this.rStart = ls;
				this.rPlainInt = false;
				this.rParenWrapped = false;
			}
			return lt;
		}

		private int parseRelational() {
			int lt = parseShift();
			while (peek() == TK_LT || peek() == TK_LE || peek() == TK_GT || peek() == TK_GE) {
				int ls = this.rStart;
				int le = this.rEnd;
				boolean lpi = this.rPlainInt;
				boolean lpw = this.rParenWrapped;
				this.pos++;
				int rt = parseShift();
				if (lt == T_FLOAT && rt == T_INT) {
					coerceExpr(T_FLOAT, rt, this.rStart, this.rEnd, this.rPlainInt, this.rParenWrapped);
				} else if (lt == T_INT && rt == T_FLOAT) {
					coerceExpr(T_FLOAT, lt, ls, le, lpi, lpw);
				}
				lt = T_BOOL;
				this.rType = T_BOOL;
				this.rStart = ls;
				this.rPlainInt = false;
				this.rParenWrapped = false;
			}
			return lt;
		}

		private int parseShift() {
			int lt = parseAdditive();
			while (peek() == TK_SHL || peek() == TK_SHR) {
				int ls = this.rStart;
				this.pos++;
				parseAdditive();
				this.rType = lt;
				this.rStart = ls;
				this.rPlainInt = false;
				this.rParenWrapped = false;
			}
			return lt;
		}

		private int parseAdditive() {
			int lt = parseMultiplicative();
			while (peek() == TK_PLUS || peek() == TK_MINUS) {
				int op = peek();
				int ls = this.rStart;
				int le = this.rEnd;
				boolean lpi = this.rPlainInt;
				boolean lpw = this.rParenWrapped;
				this.pos++;
				int rt = parseMultiplicative();
				lt = combineArith(op, lt, ls, le, lpi, lpw, rt, this.rStart, this.rEnd, this.rPlainInt, this.rParenWrapped);
				this.rType = lt;
				this.rStart = ls;
				this.rPlainInt = false;
				this.rParenWrapped = false;
			}
			return lt;
		}

		private int parseMultiplicative() {
			int lt = parseUnary();
			while (peek() == TK_STAR || peek() == TK_SLASH || peek() == TK_PERCENT) {
				int op = peek();
				int ls = this.rStart;
				int le = this.rEnd;
				boolean lpi = this.rPlainInt;
				boolean lpw = this.rParenWrapped;
				this.pos++;
				int rt = parseUnary();
				if (op == TK_PERCENT) {
					lt = combineIntTypes(lt, rt);
				} else {
					lt = combineArith(op, lt, ls, le, lpi, lpw, rt, this.rStart, this.rEnd, this.rPlainInt, this.rParenWrapped);
				}
				this.rType = lt;
				this.rStart = ls;
				this.rPlainInt = false;
				this.rParenWrapped = false;
			}
			return lt;
		}

		private int combineArith(final int op, final int lt, final int ls, final int le, final boolean lpi, final boolean lpw,
			final int rt, final int rs, final int re, final boolean rpi, final boolean rpw) {
			int effL = lt;
			int effR = rt;
			if (isFloatLike(lt) && isSignedInt(rt)) {
				int target = toFloatType(rt);
				if (rt == T_INT || lt == T_FLOAT || (isFloatVecOrScalar(lt) && vecDim(lt) == vecDim(rt))
					|| (op == TK_STAR && isMat(lt) && vecDim(rt) == matCols(lt))) {
					coerceExpr(target, rt, rs, re, rpi, rpw);
					effR = target;
				}
			} else if (isSignedInt(lt) && isFloatLike(rt)) {
				int target = toFloatType(lt);
				if (lt == T_INT || rt == T_FLOAT || (isFloatVecOrScalar(rt) && vecDim(lt) == vecDim(rt))
					|| (op == TK_STAR && isMat(rt) && vecDim(lt) == matRows(rt))) {
					coerceExpr(target, lt, ls, le, lpi, lpw);
					effL = target;
				}
			}
			if (op == TK_STAR) {
				if (isMat(effL) && isMat(effR)) {
					return matType(matCols(effR), matRows(effL));
				}
				if (isMat(effL) && isFloatVecOrScalar(effR) && effR != T_FLOAT) {
					return floatVecOfDim(matRows(effL));
				}
				if (isFloatVecOrScalar(effL) && effL != T_FLOAT && isMat(effR)) {
					return floatVecOfDim(matCols(effR));
				}
			}
			if (isMat(effL)) {
				return effL;
			}
			if (isMat(effR)) {
				return effR;
			}
			if (isFloatVecOrScalar(effL) || isFloatVecOrScalar(effR)) {
				int d = Math.max(vecDim(effL), vecDim(effR));
				return d > 0 ? floatVecOfDim(d) : T_UNKNOWN;
			}
			return combineIntTypes(effL, effR);
		}

		private int parseUnary() {
			int k = peek();
			if (k == TK_PLUS || k == TK_MINUS || k == TK_BANG || k == TK_TILDE || k == TK_INC || k == TK_DEC) {
				int st = this.starts[this.pos];
				this.pos++;
				int t = parseUnary();
				if (k == TK_BANG) {
					this.rType = T_BOOL;
					this.rPlainInt = false;
				} else if (k == TK_PLUS || k == TK_MINUS) {
					this.rType = t;
					this.rPlainInt = this.rPlainInt && !this.rParenWrapped;
				} else {
					this.rType = t;
					this.rPlainInt = false;
				}
				this.rStart = st;
				this.rParenWrapped = false;
				return this.rType;
			}
			return parsePostfix();
		}

		private int parsePostfix() {
			int t = parsePrimary();
			int st = this.rStart;
			while (this.pos < this.count) {
				int k = peek();
				if (k == TK_LBRACK) {
					this.pos++;
					parseExpr();
					int endPos = this.ends[Math.min(this.pos, this.count)];
					if (peek() == TK_RBRACK) {
						endPos = this.ends[this.pos++];
					}
					if ((t & T_ARRAY_BIT) != 0) {
						t = t & ~T_ARRAY_BIT;
					} else if (isMat(t)) {
						t = floatVecOfDim(matRows(t));
					} else if (t >= T_VEC2 && t <= T_VEC4) {
						t = T_FLOAT;
					} else if (t >= T_IVEC2 && t <= T_IVEC4) {
						t = T_INT;
					} else if (t >= T_UVEC2 && t <= T_UVEC4) {
						t = T_UINT;
					} else if (t >= T_BVEC2 && t <= T_BVEC4) {
						t = T_BOOL;
					} else {
						t = T_UNKNOWN;
					}
					this.rType = t;
					this.rStart = st;
					this.rEnd = endPos;
					this.rPlainInt = false;
					this.rParenWrapped = false;
				} else if (k == TK_DOT) {
					this.pos++;
					if (peek() == TK_IDENT) {
						String mem = textAt(this.pos);
						int endPos = this.ends[this.pos++];
						if (mem.equals("length") && peek() == TK_LPAREN) {
							this.pos++;
							if (peek() == TK_RPAREN) {
								endPos = this.ends[this.pos++];
							}
							t = T_INT;
						} else {
							t = resolveMemberType(t, mem);
						}
						this.rType = t;
						this.rStart = st;
						this.rEnd = endPos;
						this.rPlainInt = false;
						this.rParenWrapped = false;
					}
				} else if (k == TK_INC || k == TK_DEC) {
					this.rEnd = this.ends[this.pos++];
					this.rStart = st;
					this.rPlainInt = false;
					this.rParenWrapped = false;
				} else {
					break;
				}
			}
			return t;
		}

		private int parsePrimary() {
			int k = peek();
			if (k == TK_LPAREN) {
				int openStart = this.starts[this.pos++];
				int t = parseExpr();
				int closeEnd = this.rEnd;
				if (peek() == TK_RPAREN) {
					closeEnd = this.ends[this.pos++];
				}
				this.rType = t;
				this.rStart = openStart;
				this.rEnd = closeEnd;
				this.rPlainInt = false;
				this.rParenWrapped = true;
				return t;
			}
			if (k == TK_FLOAT) {
				this.rStart = this.starts[this.pos];
				this.rEnd = this.ends[this.pos++];
				this.rType = T_FLOAT;
				this.rPlainInt = false;
				this.rParenWrapped = false;
				return T_FLOAT;
			}
			if (k == TK_INT) {
				int st = this.starts[this.pos];
				int en = this.ends[this.pos++];
				this.rStart = st;
				this.rEnd = en;
				this.rType = T_INT;
				int len = en - st;
				char first = this.src.charAt(st);
				this.rPlainInt = (len == 1 && first == '0') || (first >= '1' && first <= '9');
				this.rParenWrapped = false;
				return T_INT;
			}
			if (k == TK_UINT) {
				this.rStart = this.starts[this.pos];
				this.rEnd = this.ends[this.pos++];
				this.rType = T_UINT;
				this.rPlainInt = false;
				this.rParenWrapped = false;
				return T_UINT;
			}
			if (k == TK_IDENT) {
				int tokIdx = this.pos;
				String name = textAt(this.pos++);
				if (name.equals("true") || name.equals("false")) {
					this.rStart = this.starts[tokIdx];
					this.rEnd = this.ends[tokIdx];
					this.rType = T_BOOL;
					this.rPlainInt = false;
					this.rParenWrapped = false;
					return T_BOOL;
				}
				// Sized array constructor: `float[N](a, b, ...)`
				int typeId = lookupType(name);
				if (typeId != T_UNKNOWN && peek() == TK_LBRACK) {
					int savePos = this.pos;
					skipBalanced(TK_LBRACK, TK_RBRACK);
					if (peek() == TK_LPAREN) {
						return parseArrayConstructorCall(typeId, this.starts[tokIdx]);
					}
					this.pos = savePos;
				}
				// Function or type/struct constructor call
				if (peek() == TK_LPAREN) {
					return parseCallExpr(name, typeId, this.starts[tokIdx]);
				}
				int vt = lookupVar(name);
				this.rStart = this.starts[tokIdx];
				this.rEnd = this.ends[tokIdx];
				this.rType = vt;
				this.rPlainInt = false;
				this.rParenWrapped = false;
				return vt;
			}
			// Fallback: consume one unexpected token safely
			int st = this.pos < this.count ? this.starts[this.pos] : this.src.length();
			int en = this.pos < this.count ? this.ends[this.pos] : this.src.length();
			if (this.pos < this.count && k != TK_SEMI && k != TK_RPAREN && k != TK_RBRACK && k != TK_RBRACE && k != TK_COMMA) {
				this.pos++;
			}
			this.rStart = st;
			this.rEnd = en;
			this.rType = T_UNKNOWN;
			this.rPlainInt = false;
			this.rParenWrapped = false;
			return T_UNKNOWN;
		}

		private int parseArrayConstructorCall(final int elemType, final int callStart) {
			this.pos++; // skip '('
			while (this.pos < this.count && peek() != TK_RPAREN) {
				int at = parseAssignExpr();
				if (isFloatLike(elemType) && isSignedInt(at) && toFloatType(at) == elemType) {
					coerceExpr(elemType, at, this.rStart, this.rEnd, this.rPlainInt, this.rParenWrapped);
				}
				if (peek() == TK_COMMA) {
					this.pos++;
				} else {
					break;
				}
			}
			int endPos = this.ends[Math.min(this.pos, this.count)];
			if (peek() == TK_RPAREN) {
				endPos = this.ends[this.pos++];
			}
			int res = elemType | T_ARRAY_BIT;
			this.rType = res;
			this.rStart = callStart;
			this.rEnd = endPos;
			this.rPlainInt = false;
			this.rParenWrapped = false;
			return res;
		}

		private int parseCallExpr(final String name, final int ctorType, final int callStart) {
			this.pos++; // skip '('
			// Collect argument metadata in tiny local arrays (almost all calls have <= 8 args)
			int cap = 8;
			int[] argT = new int[cap];
			int[] argS = new int[cap];
			int[] argE = new int[cap];
			boolean[] argPi = new boolean[cap];
			boolean[] argPw = new boolean[cap];
			int argc = 0;
			while (this.pos < this.count && peek() != TK_RPAREN) {
				int before = this.pos;
				int t = parseAssignExpr();
				if (argc == cap) {
					cap *= 2;
					argT = Arrays.copyOf(argT, cap);
					argS = Arrays.copyOf(argS, cap);
					argE = Arrays.copyOf(argE, cap);
					argPi = Arrays.copyOf(argPi, cap);
					argPw = Arrays.copyOf(argPw, cap);
				}
				argT[argc] = t;
				argS[argc] = this.rStart;
				argE[argc] = this.rEnd;
				argPi[argc] = this.rPlainInt;
				argPw[argc] = this.rParenWrapped;
				argc++;
				if (peek() == TK_COMMA) {
					this.pos++;
				} else if (this.pos == before) {
					this.pos++;
				} else {
					break;
				}
			}
			int endPos = this.ends[Math.min(this.pos, this.count)];
			if (peek() == TK_RPAREN) {
				endPos = this.ends[this.pos++];
			}

			int retType = resolveAndCoerceCall(name, ctorType, argc, argT, argS, argE, argPi, argPw);
			this.rType = retType;
			this.rStart = callStart;
			this.rEnd = endPos;
			this.rPlainInt = false;
			this.rParenWrapped = false;
			return retType;
		}

		private int resolveAndCoerceCall(final String name, final int ctorType, final int argc,
			final int[] argT, final int[] argS, final int[] argE, final boolean[] argPi, final boolean[] argPw) {
			// 1. Built-in type constructors: ES 3.00 accepts int directly -> do not coerce
			if (ctorType != T_UNKNOWN && ctorType < T_STRUCT_BASE) {
				return ctorType;
			}
			// 2. Struct constructors: fields do NOT implicitly convert int -> float in ES 3.00
			if (ctorType >= T_STRUCT_BASE) {
				StructDef def = this.structDefs.get(ctorType - T_STRUCT_BASE);
				if (def.fieldOrder.size() == argc) {
					for (int i = 0; i < argc; i++) {
						int ft = def.fieldOrder.get(i);
						if (isFloatLike(ft) && isSignedInt(argT[i]) && toFloatType(argT[i]) == ft) {
							coerceExpr(ft, argT[i], argS[i], argE[i], argPi[i], argPw[i]);
						}
					}
				}
				return ctorType;
			}
			// 3. User-defined functions
			List<FuncSig> overloads = this.userFuncs.get(name);
			if (overloads != null && !overloads.isEmpty()) {
				return resolveUserFuncCall(overloads, argc, argT, argS, argE, argPi, argPw);
			}
			// 4. Built-in functions
			if (FLOAT_ONLY_BUILTINS.contains(name)) {
				int maxDim = 0;
				for (int i = 0; i < argc; i++) {
					int t = argT[i];
					if (isSignedInt(t)) {
						int ft = toFloatType(t);
						coerceExpr(ft, t, argS[i], argE[i], argPi[i], argPw[i]);
						t = ft;
					}
					maxDim = Math.max(maxDim, vecDim(t));
				}
				if (name.equals("length") || name.equals("distance") || name.equals("dot") || name.equals("determinant")) {
					return T_FLOAT;
				}
				if (name.equals("cross")) {
					return T_VEC3;
				}
				if (name.equals("floatBitsToInt")) {
					return argc > 0 ? intVecOfDim(vecDim(argT[0])) : T_INT;
				}
				if (name.equals("floatBitsToUint")) {
					return argc > 0 ? uintVecOfDim(vecDim(argT[0])) : T_UINT;
				}
				if (name.equals("isnan") || name.equals("isinf")) {
					return argc > 0 ? boolVecOfDim(vecDim(argT[0])) : T_BOOL;
				}
				if (name.startsWith("pack")) {
					return T_UINT;
				}
				if (name.equals("transpose") && argc == 1 && isMat(argT[0])) {
					return matType(matRows(argT[0]), matCols(argT[0]));
				}
				if ((name.equals("inverse") || name.equals("matrixCompMult")) && argc >= 1 && isMat(argT[0])) {
					return argT[0];
				}
				if (name.equals("outerProduct") && argc == 2) {
					return matType(vecDim(argT[1]), vecDim(argT[0]));
				}
				return maxDim > 0 ? floatVecOfDim(maxDim) : T_FLOAT;
			}
			switch (name) {
				case "mix": {
					int maxDim = 0;
					for (int i = 0; i < argc; i++) {
						int t = argT[i];
						if (isSignedInt(t)) {
							int ft = toFloatType(t);
							coerceExpr(ft, t, argS[i], argE[i], argPi[i], argPw[i]);
							t = ft;
						}
						if (i < 2 || isFloatVecOrScalar(t)) {
							maxDim = Math.max(maxDim, vecDim(t));
						}
					}
					return maxDim > 0 ? floatVecOfDim(maxDim) : T_FLOAT;
				}
				case "min":
				case "max":
				case "clamp": {
					boolean anyFloat = false;
					int maxDim = 0;
					for (int i = 0; i < argc; i++) {
						if (isFloatVecOrScalar(argT[i])) {
							anyFloat = true;
						}
						maxDim = Math.max(maxDim, vecDim(argT[i]));
					}
					if (anyFloat) {
						for (int i = 0; i < argc; i++) {
							if (isSignedInt(argT[i])) {
								coerceExpr(toFloatType(argT[i]), argT[i], argS[i], argE[i], argPi[i], argPw[i]);
							}
						}
						return maxDim > 0 ? floatVecOfDim(maxDim) : T_FLOAT;
					}
					if (argc > 0 && isSignedInt(argT[0])) {
						return maxDim > 0 ? intVecOfDim(maxDim) : T_INT;
					}
					return argc > 0 ? argT[0] : T_UNKNOWN;
				}
				case "abs":
				case "sign":
					return argc > 0 ? argT[0] : T_UNKNOWN;
				case "equal":
				case "notEqual":
				case "lessThan":
				case "lessThanEqual":
				case "greaterThan":
				case "greaterThanEqual": {
					if (argc == 2) {
						if (isFloatVecOrScalar(argT[0]) && isSignedInt(argT[1]) && toFloatType(argT[1]) == argT[0]) {
							coerceExpr(argT[0], argT[1], argS[1], argE[1], argPi[1], argPw[1]);
						} else if (isSignedInt(argT[0]) && isFloatVecOrScalar(argT[1]) && toFloatType(argT[0]) == argT[1]) {
							coerceExpr(argT[1], argT[0], argS[0], argE[0], argPi[0], argPw[0]);
						}
						int d = Math.max(vecDim(argT[0]), vecDim(argT[1]));
						return d > 1 ? boolVecOfDim(d) : T_BOOL;
					}
					return T_BOOL;
				}
				case "any":
				case "all":
					return T_BOOL;
				case "not":
					return argc > 0 ? argT[0] : T_BOOL;
				case "texture":
				case "textureProj":
				case "textureLod":
				case "textureProjLod":
					if (argc >= 2 && isSignedInt(argT[1])) {
						coerceExpr(toFloatType(argT[1]), argT[1], argS[1], argE[1], argPi[1], argPw[1]);
					}
					if (argc >= 3 && isSignedInt(argT[2])) {
						coerceExpr(toFloatType(argT[2]), argT[2], argS[2], argE[2], argPi[2], argPw[2]);
					}
					return samplerReturnType(argc > 0 ? argT[0] : T_UNKNOWN);
				case "textureGrad":
				case "textureProjGrad":
					for (int i = 1; i < Math.min(argc, 4); i++) {
						if (isSignedInt(argT[i])) {
							coerceExpr(toFloatType(argT[i]), argT[i], argS[i], argE[i], argPi[i], argPw[i]);
						}
					}
					return samplerReturnType(argc > 0 ? argT[0] : T_UNKNOWN);
				case "textureOffset":
				case "textureProjOffset":
					if (argc >= 2 && isSignedInt(argT[1])) {
						coerceExpr(toFloatType(argT[1]), argT[1], argS[1], argE[1], argPi[1], argPw[1]);
					}
					// arg 2 is ivec offset -> NEVER coerce; arg 3 is optional float bias
					if (argc >= 4 && isSignedInt(argT[3])) {
						coerceExpr(toFloatType(argT[3]), argT[3], argS[3], argE[3], argPi[3], argPw[3]);
					}
					return samplerReturnType(argc > 0 ? argT[0] : T_UNKNOWN);
				case "textureLodOffset":
				case "textureProjLodOffset":
					if (argc >= 2 && isSignedInt(argT[1])) {
						coerceExpr(toFloatType(argT[1]), argT[1], argS[1], argE[1], argPi[1], argPw[1]);
					}
					if (argc >= 3 && isSignedInt(argT[2])) {
						coerceExpr(toFloatType(argT[2]), argT[2], argS[2], argE[2], argPi[2], argPw[2]);
					}
					// arg 3 is ivec offset -> NEVER coerce
					return samplerReturnType(argc > 0 ? argT[0] : T_UNKNOWN);
				case "textureGradOffset":
				case "textureProjGradOffset":
					for (int i = 1; i < Math.min(argc, 4); i++) {
						if (isSignedInt(argT[i])) {
							coerceExpr(toFloatType(argT[i]), argT[i], argS[i], argE[i], argPi[i], argPw[i]);
						}
					}
					// arg 4 is ivec offset -> NEVER coerce
					return samplerReturnType(argc > 0 ? argT[0] : T_UNKNOWN);
				case "textureGather":
				case "iris_gather":
				case "textureGatherOffset":
					if (argc >= 2 && isSignedInt(argT[1])) {
						coerceExpr(toFloatType(argT[1]), argT[1], argS[1], argE[1], argPi[1], argPw[1]);
					}
					return samplerReturnType(argc > 0 ? argT[0] : T_UNKNOWN);
				case "texelFetch":
				case "texelFetchOffset":
					return samplerReturnType(argc > 0 ? argT[0] : T_UNKNOWN);
				case "textureSize":
					if (argc > 0 && (argT[0] == T_SAMP3D || argT[0] == T_ISAMP3D || argT[0] == T_USAMP3D || argT[0] == T_SHADOW3D)) {
						return T_IVEC3;
					}
					return T_IVEC2;
				case "intBitsToFloat":
				case "uintBitsToFloat":
					return argc > 0 ? floatVecOfDim(vecDim(argT[0])) : T_FLOAT;
				case "unpackUnorm2x16":
				case "unpackSnorm2x16":
				case "unpackHalf2x16":
					return T_VEC2;
				case "unpackUnorm4x8":
				case "unpackSnorm4x8":
					return T_VEC4;
				case "bitCount":
				case "findMSB":
				case "findLSB":
					return argc > 0 ? intVecOfDim(vecDim(argT[0])) : T_INT;
				case "bitfieldExtract":
				case "bitfieldInsert":
				case "bitfieldReverse":
					return argc > 0 ? argT[0] : T_INT;
				default:
					return T_UNKNOWN;
			}
		}

		private int resolveUserFuncCall(final List<FuncSig> overloads, final int argc,
			final int[] argT, final int[] argS, final int[] argE, final boolean[] argPi, final boolean[] argPw) {
			FuncSig exact = null;
			FuncSig widened = null;
			int widenedCount = 0;
			int arityMatches = 0;
			FuncSig singleArity = null;
			for (int i = 0; i < overloads.size(); i++) {
				FuncSig sig = overloads.get(i);
				if (sig.paramTypes.length != argc) {
					continue;
				}
				arityMatches++;
				singleArity = sig;
				boolean isExact = true;
				boolean isCompatible = true;
				for (int p = 0; p < argc; p++) {
					int pt = sig.paramTypes[p];
					int at = argT[p];
					if (pt == T_UNKNOWN || at == T_UNKNOWN) {
						isExact = false;
						continue;
					}
					if (pt == at) {
						continue;
					}
					isExact = false;
					if (!sig.paramIsOut[p] && isFloatLike(pt) && isSignedInt(at) && toFloatType(at) == pt) {
						continue;
					}
					isCompatible = false;
					break;
				}
				if (isExact) {
					exact = sig;
					break;
				}
				if (isCompatible) {
					widened = sig;
					widenedCount++;
				}
			}
			if (exact != null) {
				return exact.returnType;
			}
			FuncSig chosen = arityMatches == 1 ? singleArity : (widenedCount == 1 ? widened : null);
			if (chosen != null) {
				for (int p = 0; p < argc; p++) {
					int pt = chosen.paramTypes[p];
					int at = argT[p];
					if (!chosen.paramIsOut[p] && isFloatLike(pt) && isSignedInt(at) && toFloatType(at) == pt) {
						coerceExpr(pt, at, argS[p], argE[p], argPi[p], argPw[p]);
					}
				}
				return chosen.returnType;
			}
			// Multiple ambiguous overloads: coerce param p only if ALL same-arity overloads agree on exact float target
			if (arityMatches > 1) {
				int commonRet = T_UNKNOWN;
				boolean firstRet = true;
				for (int p = 0; p < argc; p++) {
					int agreed = T_UNKNOWN;
					boolean ok = true;
					for (int i = 0; i < overloads.size(); i++) {
						FuncSig sig = overloads.get(i);
						if (sig.paramTypes.length != argc) {
							continue;
						}
						if (p == 0) {
							if (firstRet) {
								commonRet = sig.returnType;
								firstRet = false;
							} else if (commonRet != sig.returnType) {
								commonRet = T_UNKNOWN;
							}
						}
						if (sig.paramIsOut[p] || !isFloatLike(sig.paramTypes[p])) {
							ok = false;
							break;
						}
						if (agreed == T_UNKNOWN) {
							agreed = sig.paramTypes[p];
						} else if (agreed != sig.paramTypes[p]) {
							ok = false;
							break;
						}
					}
					if (ok && agreed != T_UNKNOWN && isSignedInt(argT[p]) && toFloatType(argT[p]) == agreed) {
						coerceExpr(agreed, argT[p], argS[p], argE[p], argPi[p], argPw[p]);
					}
				}
				return commonRet;
			}
			return T_UNKNOWN;
		}

		private void coerceExpr(final int targetFloatType, final int srcType, final int start, final int end,
			final boolean plainInt, final boolean parenWrapped) {
			if (!this.recordEdits || start < 0 || end <= start || end > this.mainSrc.length()) {
				return;
			}
			int seq = this.nextSeq++;
			if (targetFloatType == T_FLOAT && srcType == T_INT) {
				if (plainInt) {
					this.inserts.add(new Insert(end, true, seq, ".0"));
				} else if (parenWrapped) {
					this.inserts.add(new Insert(start, false, seq, "float"));
				} else {
					this.inserts.add(new Insert(start, false, seq, "float("));
					this.inserts.add(new Insert(end, true, seq, ")"));
				}
				return;
			}
			String cast;
			if (targetFloatType == T_VEC2 && srcType == T_IVEC2) {
				cast = "vec2";
			} else if (targetFloatType == T_VEC3 && srcType == T_IVEC3) {
				cast = "vec3";
			} else if (targetFloatType == T_VEC4 && srcType == T_IVEC4) {
				cast = "vec4";
			} else {
				return;
			}
			if (parenWrapped) {
				this.inserts.add(new Insert(start, false, seq, cast));
			} else {
				this.inserts.add(new Insert(start, false, seq, cast + "("));
				this.inserts.add(new Insert(end, true, seq, ")"));
			}
		}

		private int resolveMemberType(final int baseType, final String member) {
			if ((baseType & T_ARRAY_BIT) != 0 || baseType == T_UNKNOWN) {
				return T_UNKNOWN;
			}
			if (baseType >= T_STRUCT_BASE) {
				StructDef def = this.structDefs.get(baseType - T_STRUCT_BASE);
				Integer ft = def.fields.get(member);
				return ft != null ? ft : T_UNKNOWN;
			}
			int len = member.length();
			if (len < 1 || len > 4) {
				return T_UNKNOWN;
			}
			if (baseType >= T_VEC2 && baseType <= T_VEC4) {
				return floatVecOfDim(len);
			}
			if (baseType >= T_IVEC2 && baseType <= T_IVEC4) {
				return intVecOfDim(len);
			}
			if (baseType >= T_UVEC2 && baseType <= T_UVEC4) {
				return uintVecOfDim(len);
			}
			if (baseType >= T_BVEC2 && baseType <= T_BVEC4) {
				return boolVecOfDim(len);
			}
			return T_UNKNOWN;
		}

		private static int samplerReturnType(final int st) {
			if (st == T_SHADOW2D || st == T_SHADOW3D) {
				return T_FLOAT;
			}
			if (st == T_ISAMP2D || st == T_ISAMP3D) {
				return T_IVEC4;
			}
			if (st == T_USAMP2D || st == T_USAMP3D) {
				return T_UVEC4;
			}
			return T_VEC4;
		}

		private static boolean isSignedInt(final int t) {
			return t >= T_INT && t <= T_IVEC4;
		}

		private static boolean isFloatVecOrScalar(final int t) {
			return t >= T_FLOAT && t <= T_VEC4;
		}

		private static boolean isMat(final int t) {
			return t >= T_MAT2 && t <= T_MAT4;
		}

		private static boolean isFloatLike(final int t) {
			return (t >= T_FLOAT && t <= T_VEC4) || (t >= T_MAT2 && t <= T_MAT4);
		}

		private static int toFloatType(final int t) {
			switch (t) {
				case T_INT: return T_FLOAT;
				case T_IVEC2: return T_VEC2;
				case T_IVEC3: return T_VEC3;
				case T_IVEC4: return T_VEC4;
				default: return T_UNKNOWN;
			}
		}

		private static int vecDim(final int t) {
			if (t == T_FLOAT || t == T_INT || t == T_UINT || t == T_BOOL) return 1;
			if (t == T_VEC2 || t == T_IVEC2 || t == T_UVEC2 || t == T_BVEC2) return 2;
			if (t == T_VEC3 || t == T_IVEC3 || t == T_UVEC3 || t == T_BVEC3) return 3;
			if (t == T_VEC4 || t == T_IVEC4 || t == T_UVEC4 || t == T_BVEC4) return 4;
			return 0;
		}

		private static int floatVecOfDim(final int d) {
			switch (d) {
				case 1: return T_FLOAT;
				case 2: return T_VEC2;
				case 3: return T_VEC3;
				case 4: return T_VEC4;
				default: return T_UNKNOWN;
			}
		}

		private static int intVecOfDim(final int d) {
			switch (d) {
				case 1: return T_INT;
				case 2: return T_IVEC2;
				case 3: return T_IVEC3;
				case 4: return T_IVEC4;
				default: return T_UNKNOWN;
			}
		}

		private static int uintVecOfDim(final int d) {
			switch (d) {
				case 1: return T_UINT;
				case 2: return T_UVEC2;
				case 3: return T_UVEC3;
				case 4: return T_UVEC4;
				default: return T_UNKNOWN;
			}
		}

		private static int boolVecOfDim(final int d) {
			switch (d) {
				case 1: return T_BOOL;
				case 2: return T_BVEC2;
				case 3: return T_BVEC3;
				case 4: return T_BVEC4;
				default: return T_UNKNOWN;
			}
		}

		private static int matCols(final int t) {
			if (t >= T_MAT2 && t <= T_MAT2X4) return 2;
			if (t >= T_MAT3X2 && t <= T_MAT3X4) return 3;
			if (t >= T_MAT4X2 && t <= T_MAT4) return 4;
			return 0;
		}

		private static int matRows(final int t) {
			switch (t) {
				case T_MAT2: case T_MAT3X2: case T_MAT4X2: return 2;
				case T_MAT2X3: case T_MAT3: case T_MAT4X3: return 3;
				case T_MAT2X4: case T_MAT3X4: case T_MAT4: return 4;
				default: return 0;
			}
		}

		private static int matType(final int cols, final int rows) {
			if (cols == 2) return rows == 2 ? T_MAT2 : rows == 3 ? T_MAT2X3 : rows == 4 ? T_MAT2X4 : T_UNKNOWN;
			if (cols == 3) return rows == 2 ? T_MAT3X2 : rows == 3 ? T_MAT3 : rows == 4 ? T_MAT3X4 : T_UNKNOWN;
			if (cols == 4) return rows == 2 ? T_MAT4X2 : rows == 3 ? T_MAT4X3 : rows == 4 ? T_MAT4 : T_UNKNOWN;
			return T_UNKNOWN;
		}

		private static int combineIntTypes(final int lt, final int rt) {
			int d = Math.max(vecDim(lt), vecDim(rt));
			if ((lt >= T_UINT && lt <= T_UVEC4) || (rt >= T_UINT && rt <= T_UVEC4)) {
				return d > 0 ? uintVecOfDim(d) : T_UINT;
			}
			if (isSignedInt(lt) || isSignedInt(rt)) {
				return d > 0 ? intVecOfDim(d) : T_INT;
			}
			return lt != T_UNKNOWN ? lt : rt;
		}
	}
}
