package dev.gaius.fabric.rt;

import java.util.ArrayList;
import java.util.List;

/**
 * Runtime side of the Fabric weaver: counts entrypoint runs and handler calls (the "behaviour verified" state) and
 * isolates failures per mod. Kept tiny: one array write per woven call.
 */
public final class Rt {
    private static int[] hits = new int[0];
    private static String[] labels = new String[0];
    private static final List<String> events = new ArrayList<>();
    private static final List<String> disabled = new ArrayList<>();
    private static boolean safeMode;
    private static String[] modIds = new String[0];

    private Rt() {
    }

    /** Called by the generated boot method with the number of woven sites. */
    public static void init(int sites, boolean safe, String[] siteLabels) {
        hits = new int[sites];
        labels = siteLabels;
        safeMode = safe;
        System.out.println("[fabric] " + sites + " woven site(s), safe mode " + safe);
        publish();
    }

    public static void mods(String[] ids) {
        modIds = ids;
    }

    public static boolean isModLoaded(String id) {
        for (String m : modIds) {
            if (m.equals(id)) {
                return !disabled.contains(id);
            }
        }
        return false;
    }

    public static boolean safeMode() {
        return safeMode;
    }

    public static void hit(int site) {
        if (hits[site]++ == 0) {
            System.out.println("[fabric] behaviour verified: " + labels[site]);
            publish();
        }
    }

    public static int hits(int site) {
        return hits[site];
    }

    public static boolean enabled(String modId) {
        return !safeMode && !disabled.contains(modId);
    }

    public static void entered(String modId, String phase) {
        events.add("entered " + modId + " " + phase);
        System.out.println("[fabric] entered " + modId + " " + phase);
        publish();
        System.out.println("[fabric] status " + json());
    }

    public static void failed(String modId, String phase, Throwable t) {
        disabled.add(modId);
        events.add("failed " + modId + " " + phase + " " + t);
        System.out.println("[fabric] FAILED " + modId + " " + phase + ": " + t + " (mod disabled)");
        publish();
    }

    private static String q(String v) {
        StringBuilder b = new StringBuilder("\"");
        for (int i = 0; i < v.length(); i++) {
            char c = v.charAt(i);
            if (c == '"' || c == '\\') {
                b.append('\\').append(c);
            } else if (c < 0x20) {
                b.append(' ');
            } else {
                b.append(c);
            }
        }
        return b.append('"').toString();
    }

    /** JSON for the page: {"safeMode":b,"events":[...],"sites":[{"label":s,"hits":n}]} at globalThis.__gaiusFabric. */
    public static String json() {
        StringBuilder b = new StringBuilder("{\"safeMode\":").append(safeMode).append(",\"disabled\":[");
        for (int i = 0; i < disabled.size(); i++) {
            b.append(i > 0 ? "," : "").append(q(disabled.get(i)));
        }
        b.append("],\"events\":[");
        for (int i = 0; i < events.size(); i++) {
            b.append(i > 0 ? "," : "").append(q(events.get(i)));
        }
        b.append("],\"sites\":[");
        for (int i = 0; i < hits.length; i++) {
            b.append(i > 0 ? "," : "").append("{\"label\":").append(q(labels[i])).append(",\"hits\":")
                .append(hits[i]).append('}');
        }
        return b.append("]}").toString();
    }

    private static void publish() {
        try {
            Js.publish(json());
        } catch (Throwable t) {
            // not running in a page (JVM tests): nothing to publish to
        }
    }

    /** One line per event, then one hits line per site. */
    public static String snapshot() {
        StringBuilder b = new StringBuilder();
        for (String e : events) {
            b.append(e).append('\n');
        }
        for (int i = 0; i < hits.length; i++) {
            b.append("site ").append(i).append(" hits ").append(hits[i]).append('\n');
        }
        return b.toString();
    }
}
