package dev.gaius.browser;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import dev.gaius.shader2.glsl.GlslPreprocessor;
import dev.gaius.shader2.glsl.GlslTranslator;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;
import net.minecraft.client.Camera;
import net.minecraft.client.Minecraft;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.core.BlockPos;
import net.minecraft.resources.ResourceKey;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.LightLayer;
import net.minecraft.world.level.material.FogType;
import org.teavm.jso.JSBody;

/**
 * Opt-in (GAIUS_SHADER2=1 builds only). Runs the shader pack GLSL preprocessor and translator (derived from
 * chiikabu/webcraft, Apache-2.0, see NOTICE) inside the game. The page puts a request on
 * globalThis.GaiusShaderOverride.request ({programs: [{name, base}]}) with the pack's text files in
 * GaiusShaderOverride.files (path -> text); {@link #poll()} (called from the section compiler hook) translates
 * each program to GLSL ES 3.00 in the vanilla terrain vertex interface and hands the results back through
 * GaiusShaderOverride.onTranslated(name, vertexEssl, fragmentEssl, notes, errors). Original Gaius code (MIT).
 */
public final class Shader2Pack {
    private static boolean busy;
    private static long frameCounter;

    private Shader2Pack() {
    }

    @JSBody(script = "var o = globalThis.GaiusShaderOverride; if (!o || !o.request) return null;"
            + "var r = o.request; o.request = null; return JSON.stringify(r);")
    private static native String takeRequest();

    @JSBody(params = "path", script = "var o = globalThis.GaiusShaderOverride; var f = o && o.files;"
            + "var v = f ? f[path] : null; return typeof v === 'string' ? v : null;")
    private static native String file(String path);

    @JSBody(params = {"name", "vertex", "fragment", "notes", "errors", "comments"}, script = "var o = globalThis.GaiusShaderOverride;"
            + "if (o && typeof o.onTranslated === 'function') { o.onTranslated(name, vertex, fragment, notes, errors, comments); }")
    private static native void deliver(String name, String vertex, String fragment, String notes, String errors,
            String comments);

    @JSBody(script = "var o = globalThis.GaiusShaderOverride; if (!o || !o.reload) return false; o.reload = false; return true;")
    private static native boolean takeReload();

    @JSBody(script = "var o = globalThis.GaiusShaderOverride; return !!(o && o.wantFrame === true);")
    private static native boolean wantsFrame();

    @JSBody(params = {"frameCounter", "gameTime", "dayTime", "rainLevel", "thunderLevel", "cameraX", "cameraY",
        "cameraZ", "yaw", "pitch", "fov", "windowWidth", "windowHeight", "renderWidth", "renderHeight",
        "eyeBlockLight", "eyeSkyLight", "isEyeInWater", "dimension", "inWorld"},
        script = "var o = globalThis.GaiusShaderOverride; if (!o || o.wantFrame !== true) return;"
        + "var f = o.frame; if (!(f instanceof Float64Array) || f.length !== 20) { f = new Float64Array(20); o.frame = f; }"
        + "f[0]=frameCounter; f[1]=gameTime; f[2]=dayTime; f[3]=rainLevel; f[4]=thunderLevel;"
        + "f[5]=cameraX; f[6]=cameraY; f[7]=cameraZ; f[8]=yaw; f[9]=pitch; f[10]=fov;"
        + "f[11]=windowWidth; f[12]=windowHeight; f[13]=renderWidth; f[14]=renderHeight;"
        + "f[15]=eyeBlockLight; f[16]=eyeSkyLight; f[17]=isEyeInWater; f[18]=dimension; f[19]=inWorld;")
    private static native void publishFrameJs(double frameCounter, double gameTime, double dayTime, double rainLevel,
        double thunderLevel, double cameraX, double cameraY, double cameraZ, double yaw, double pitch, double fov,
        double windowWidth, double windowHeight, double renderWidth, double renderHeight, double eyeBlockLight,
        double eyeSkyLight, double isEyeInWater, double dimension, double inWorld);

    private static void publishFrame() {
        Minecraft minecraft = Minecraft.getInstance();
        if (minecraft == null || !minecraft.isSameThread() || !wantsFrame()) {
            return;
        }
        long gameTime = 0L;
        long dayTime = 0L;
        float rainLevel = 0.0F;
        float thunderLevel = 0.0F;
        double cameraX = 0.0;
        double cameraY = 0.0;
        double cameraZ = 0.0;
        float yaw = 0.0F;
        float pitch = 0.0F;
        float fov = 0.0F;
        int eyeBlockLight = 0;
        int eyeSkyLight = 0;
        int isEyeInWater = 0;
        int dimension = 0;
        boolean inWorld = minecraft.level != null;
        if (inWorld) {
            Level level = minecraft.level;
            gameTime = level.getGameTime();
            dayTime = level.getOverworldClockTime();
            float partialTicks = minecraft.getDeltaTracker().getGameTimeDeltaPartialTick(false);
            rainLevel = level.getRainLevel(partialTicks);
            thunderLevel = level.getThunderLevel(partialTicks);
            ResourceKey<Level> key = level.dimension();
            dimension = Level.OVERWORLD.equals(key) ? 0 : Level.NETHER.equals(key) ? -1 : Level.END.equals(key) ? 1 : -2;
            LocalPlayer player = minecraft.player;
            if (player != null) {
                Camera camera = minecraft.gameRenderer.mainCamera();
                cameraX = camera.position().x;
                cameraY = camera.position().y;
                cameraZ = camera.position().z;
                yaw = camera.yaw();
                pitch = camera.xRot();
                fov = camera.getFov();
                isEyeInWater = camera.getFluidInCamera() == FogType.WATER ? 1 : 0;
                BlockPos pos = player.blockPosition();
                eyeBlockLight = level.getBrightness(LightLayer.BLOCK, pos);
                eyeSkyLight = level.getBrightness(LightLayer.SKY, pos);
            }
        }
        publishFrameJs(frameCounter++, gameTime, dayTime, rainLevel, thunderLevel, cameraX, cameraY, cameraZ, yaw,
            pitch, fov, minecraft.getWindow().getWidth(), minecraft.getWindow().getHeight(),
            minecraft.gameRenderer.mainRenderTarget().width, minecraft.gameRenderer.mainRenderTarget().height,
            eyeBlockLight, eyeSkyLight, isEyeInWater, dimension, inWorld ? 1 : 0);
    }

    /** Services a pending translation or resource-reload request, if any. Cheap when there is none. */
    public static void poll() {
        if (busy) {
            return;
        }
        publishFrame();
        if (takeReload()) {
            Minecraft minecraft = Minecraft.getInstance();
            if (minecraft != null) {
                minecraft.execute(() -> minecraft.reloadResourcePacks());
            }
        }
        String json = takeRequest();
        if (json == null) {
            return;
        }
        busy = true;
        try {
            JsonObject request = JsonParser.parseString(json).getAsJsonObject();
            JsonArray programs = request.getAsJsonArray("programs");
            boolean instanced = !request.has("instanced") || request.get("instanced").getAsBoolean();
            for (JsonElement element : programs) {
                JsonObject program = element.getAsJsonObject();
                boolean fullscreen = program.has("mode") && "fullscreen".equals(program.get("mode").getAsString());
                translate(program.get("name").getAsString(), program.get("base").getAsString(), instanced, fullscreen);
            }
        } catch (RuntimeException error) {
            deliver("", "", "", "", "request failed: " + error, "");
        } finally {
            busy = false;
        }
    }

    private static Map<String, String> macros() {
        Map<String, String> m = new LinkedHashMap<>();
        m.put("MC_VERSION", "260300");
        m.put("MC_GL_VERSION", "330");
        m.put("MC_GLSL_VERSION", "330");
        m.put("IS_IRIS", "");
        m.put("IRIS_VERSION", "10900");
        m.put("IRIS_TAG_SUPPORT", "2");
        m.put("MC_OS_UNKNOWN", "");
        m.put("MC_GL_VENDOR_OTHER", "");
        m.put("MC_GL_RENDERER_OTHER", "");
        m.put("MC_RENDER_QUALITY", "1.0");
        m.put("MC_SHADOW_QUALITY", "1.0");
        m.put("MC_HAND_DEPTH", "0.125");
        m.put("MC_MIPMAP_LEVEL", "4");
        m.put("MAX_COLOR_BUFFERS", "16");
        m.put("MC_OLD_LIGHTING", "");
        m.put("MC_OLD_HAND_LIGHT", "");
        m.put("PPT_NONE", "0");
        m.put("PPT_RAIN", "1");
        m.put("PPT_SNOW", "2");
        String[] stages = {"NONE", "SKY", "SUNSET", "CUSTOM_SKY", "SUN", "MOON", "STARS", "VOID", "TERRAIN_SOLID",
            "TERRAIN_CUTOUT_MIPPED", "TERRAIN_CUTOUT", "ENTITIES", "BLOCK_ENTITIES", "DESTROY", "OUTLINE", "DEBUG",
            "HAND_SOLID", "TERRAIN_TRANSLUCENT", "TRIPWIRE", "PARTICLES", "CLOUDS", "RAIN_SNOW", "WORLD_BORDER",
            "HAND_TRANSLUCENT"};
        for (int i = 0; i < stages.length; i++) {
            m.put("MC_RENDER_STAGE_" + stages[i], Integer.toString(i));
        }
        return m;
    }

    private static void translate(String name, String base, boolean instanced, boolean fullscreen) {
        StringBuilder notes = new StringBuilder();
        StringBuilder errors = new StringBuilder();
        String[] essl = new String[2];
        StringBuilder comments = new StringBuilder();
        GlslPreprocessor.Loader loader = path -> {
            String text = file(path.startsWith("/") ? path.substring(1) : path);
            if (text == null) {
                text = file("shaders" + (path.startsWith("/") ? path : "/" + path));
            }
            return text;
        };
        String[] extensions = {".vsh", ".fsh"};
        for (int stage = 0; stage < 2; stage++) {
            if (fullscreen && stage == 0 && loader.load("/" + base + extensions[0]) == null) {
                essl[0] = "";
                continue;
            }
            GlslPreprocessor.Result result = new GlslPreprocessor(loader, macros(), new HashMap<>())
                    .process("/" + base + extensions[stage]);
            if (stage == 1) {
                // Original comments of active branches and includes: the DRAWBUFFERS/RENDERTARGETS directives live there.
                comments.append(String.join("\n", result.comments));
            }
            for (String error : result.errors) {
                errors.append(error).append('\n');
            }
            GlslTranslator.Output out = fullscreen
                    ? GlslTranslator.translate(result.code.toString(), stage == 0, result.version,
                            false, false, false, false, true, false)
                    : GlslTranslator.translate(result.code.toString(), stage == 0, result.version,
                            true, false, false, false, true, instanced && stage == 0);
            for (String note : out.notes) {
                notes.append(note).append('\n');
            }
            essl[stage] = out.source;
        }
        deliver(name, essl[0], essl[1], notes.toString(), errors.toString(), comments.toString());
    }
}
