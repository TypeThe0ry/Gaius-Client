package dev.gaius.fabric;

import java.util.ArrayList;
import java.util.List;

/** Dotted-numeric version comparison and the subset of Fabric version predicates we accept. Original code. */
final class Version {
    private Version() {
    }

    static int[] parts(String v) {
        String core = v;
        int cut = core.indexOf('-');
        if (cut >= 0) {
            core = core.substring(0, cut);
        }
        cut = core.indexOf('+');
        if (cut >= 0) {
            core = core.substring(0, cut);
        }
        String[] ps = core.split("\\.");
        int[] r = new int[ps.length];
        for (int i = 0; i < ps.length; i++) {
            String x = ps[i];
            if (x.equals("x") || x.equals("X") || x.equals("*")) {
                r[i] = -1;
            } else {
                try {
                    r[i] = Integer.parseInt(x);
                } catch (NumberFormatException e) {
                    throw new IllegalArgumentException("unsupported version component '" + x + "' in '" + v + "'");
                }
            }
        }
        return r;
    }

    static int compare(String a, String b) {
        int[] x = parts(a);
        int[] y = parts(b);
        int n = Math.max(x.length, y.length);
        for (int i = 0; i < n; i++) {
            int u = i < x.length ? x[i] : 0;
            int v = i < y.length ? y[i] : 0;
            if (u != v) {
                return Integer.compare(u, v);
            }
        }
        return 0;
    }

    /** One predicate string, e.g. ">=1.2 <2", "~26.3", "26.x", "*". Space-separated terms are ANDed. */
    static boolean matchesOne(String pred, String version) {
        String t = pred.trim();
        if (t.isEmpty() || t.equals("*")) {
            return true;
        }
        for (String term : t.split("\\s+")) {
            if (!term(term, version)) {
                return false;
            }
        }
        return true;
    }

    private static boolean term(String term, String version) {
        if (term.equals("*")) {
            return true;
        }
        String op = "=";
        String rest = term;
        for (String o : new String[] {">=", "<=", ">", "<", "=", "~", "^"}) {
            if (term.startsWith(o)) {
                op = o;
                rest = term.substring(o.length());
                break;
            }
        }
        if (rest.contains("x") || rest.contains("*")) {
            int[] w = parts(rest);
            int[] v = parts(version);
            for (int i = 0; i < w.length; i++) {
                if (w[i] != -1 && (i >= v.length || v[i] != w[i])) {
                    return false;
                }
            }
            return true;
        }
        int c = compare(version, rest);
        switch (op) {
            case ">=": return c >= 0;
            case "<=": return c <= 0;
            case ">": return c > 0;
            case "<": return c < 0;
            case "~": {
                int[] w = parts(rest);
                int[] v = parts(version);
                int keep = Math.max(1, w.length - 1);
                if (w.length == 1) {
                    keep = 1;
                }
                if (c < 0) {
                    return false;
                }
                for (int i = 0; i < keep; i++) {
                    if (i >= v.length || v[i] != w[i]) {
                        return false;
                    }
                }
                return true;
            }
            case "^": {
                int[] w = parts(rest);
                int[] v = parts(version);
                if (c < 0) {
                    return false;
                }
                return v.length > 0 && v[0] == w[0];
            }
            default:
                return c == 0;
        }
    }

    /** A depends/breaks value: string or array of strings (any-of). */
    static boolean matches(Object spec, String version) {
        if (spec instanceof String) {
            return matchesOne((String) spec, version);
        }
        List<Object> l = Json.arr(spec);
        if (l == null) {
            throw new IllegalArgumentException("version predicate must be a string or array");
        }
        List<String> any = new ArrayList<>();
        for (Object o : l) {
            any.add(String.valueOf(o));
        }
        for (String p : any) {
            if (matchesOne(p, version)) {
                return true;
            }
        }
        return false;
    }
}
