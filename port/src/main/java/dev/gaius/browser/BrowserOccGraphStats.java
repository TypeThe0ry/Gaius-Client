package dev.gaius.browser;

import org.teavm.jso.JSBody;

/**
 * Measurement-only counters for SectionOcclusionGraph (built only with GAIUS_OCCGRAPH_STATS=1).
 * Events are pushed into window.__occLog; no behavior of the graph is changed.
 */
public final class BrowserOccGraphStats {
    public static int updates;
    public static int updatesCaptured;
    public static int invCamera;
    public static int invLoaded;
    public static int invAll;
    public static int fullScheduled;
    public static int partialRuns;
    public static int runUpdatesCalls;
    public static long nodes;
    public static long edges;
    public static long sectionLookups;
    public static long nodeMapGets;
    public static long nodeMapPuts;
    private static double fullStart;
    private static long fullNodes0;
    private static long fullEdges0;
    private static long fullLook0;
    private static long fullGet0;
    private static double fullMsTotal;
    private static double fullMsMax;
    private static int fullOver50;
    private static double partialStart;
    private static double partialMsTotal;
    private static int lastReason;

    private BrowserOccGraphStats() {
    }

    public static void update(boolean captured) {
        updates++;
        if (captured) {
            updatesCaptured++;
        }
        if (updates % 60 == 0) {
            push(2, now(), updates, updatesCaptured, invCamera, invLoaded, invAll, fullScheduled, partialRuns,
                    partialMsTotal, fullMsTotal, fullMsMax, fullOver50, nodes, edges, sectionLookups,
                    nodeMapGets, nodeMapPuts);
        }
    }

    public static void invalidateCamera() {
        invCamera++;
    }

    public static void invalidateLoaded() {
        invLoaded++;
    }

    public static void invalidateAny() {
        invAll++;
    }

    public static void fullBegin() {
        fullScheduled++;
        fullStart = now();
        fullNodes0 = nodes;
        fullEdges0 = edges;
        fullLook0 = sectionLookups;
        fullGet0 = nodeMapGets;
    }

    public static void fullEnd() {
        double ms = now() - fullStart;
        fullMsTotal += ms;
        if (ms > fullMsMax) {
            fullMsMax = ms;
        }
        if (ms > 50.0) {
            fullOver50++;
        }
        push(1, fullStart, ms, nodes - fullNodes0, edges - fullEdges0, sectionLookups - fullLook0,
                nodeMapGets - fullGet0, updates, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    }

    public static void partialBegin() {
        partialRuns++;
        partialStart = now();
    }

    public static void partialEnd() {
        partialMsTotal += now() - partialStart;
    }

    public static void runUpdates() {
        runUpdatesCalls++;
    }

    public static void node() {
        nodes++;
    }

    public static void edge() {
        edges++;
    }

    public static void lookup() {
        sectionLookups++;
    }

    public static void mapGet() {
        nodeMapGets++;
    }

    public static void mapPut() {
        nodeMapPuts++;
    }

    @JSBody(script = "return performance.now();")
    private static native double now();

    @JSBody(params = {"k", "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "l", "m", "n", "o", "p", "q", "r"},
            script = "const L=globalThis.__occLog||(globalThis.__occLog=[]);"
                    + "if(L.length<200000)L.push([k,a,b,c,d,e,f,g,h,i,j,l,m,n,o,p,q,r]);")
    private static native void push(int k, double a, double b, double c, double d, double e, double f,
            double g, double h, double i, double j, double l, double m, double n, double o, double p,
            double q, double r);
}
