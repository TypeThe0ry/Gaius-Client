package dev.gaius.fabric;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/** One diagnostic. The same object feeds the console line, the JSON receipt and the in-game status table. */
final class Finding {
    enum Sev { ERROR, WARN, INFO }

    final Sev sev;
    final String code;
    final String mod;
    final String message;

    Finding(Sev sev, String code, String mod, String message) {
        this.sev = sev;
        this.code = code;
        this.mod = mod;
        this.message = message;
    }

    String line() {
        return "[fabric] " + sev + " " + code + (mod == null ? "" : " mod=" + mod) + ": " + message;
    }

    Map<String, Object> json() {
        return Json.map("severity", sev.name(), "code", code, "mod", mod, "message", message);
    }

    static boolean hasError(List<Finding> l) {
        for (Finding f : l) {
            if (f.sev == Sev.ERROR) {
                return true;
            }
        }
        return false;
    }

    static List<Object> toJson(List<Finding> l) {
        List<Object> r = new ArrayList<>();
        for (Finding f : l) {
            r.add(f.json());
        }
        return r;
    }
}
