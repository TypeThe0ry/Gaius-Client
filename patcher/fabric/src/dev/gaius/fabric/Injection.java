package dev.gaius.fabric;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/** One requested change to a game class, extracted from a mod's Mixin class. */
final class Injection {
    enum Kind { INJECT_HEAD, INJECT_RETURN, MODIFY_RETURN, ACCESSOR_GET, ACCESSOR_SET, INVOKER }

    Kind kind;
    ModJar mod;
    int modIndex;
    String configPath;
    int configIndex;
    int priority = 1000;
    int declIndex;
    String mixinClass;      // internal name
    String targetClass;     // internal name, official namespace
    String selector;        // as resolved through the refmap
    String declaredSelector;
    String handlerName;
    String handlerDesc;
    boolean handlerStatic;
    boolean cancellable;
    boolean optional;
    boolean mutable;        // @Mutable accessor setter: the final modifier is dropped from the field
    String field;           // accessors
    int site = -1;          // global site number, assigned during weaving (stable order)
    // result
    int hits;
    String resolvedMethod;  // name + desc
    String refmapNote;

    String label() {
        return mod.id + ":" + mixinClass.substring(mixinClass.lastIndexOf('/') + 1) + "." + handlerName;
    }

    String kindName() {
        switch (kind) {
            case INJECT_HEAD: return "inject@HEAD";
            case INJECT_RETURN: return "inject@RETURN";
            case MODIFY_RETURN: return "modifyReturnValue@RETURN";
            case ACCESSOR_GET: return "accessor-get";
            case INVOKER: return "invoker";
            default: return "accessor-set";
        }
    }

    /** Key identifying the thing written: used for conflict detection. */
    String writePoint() {
        if (kind == Kind.MODIFY_RETURN || (kind == Kind.INJECT_RETURN && cancellable)) {
            return targetClass + "#" + (resolvedMethod == null ? selector : resolvedMethod) + "@return-value";
        }
        if (kind == Kind.INJECT_HEAD && cancellable) {
            return targetClass + "#" + (resolvedMethod == null ? selector : resolvedMethod) + "@cancel";
        }
        if (kind == Kind.ACCESSOR_GET || kind == Kind.ACCESSOR_SET || kind == Kind.INVOKER) {
            return targetClass + "#accessor:" + handlerName + handlerDesc;
        }
        return null;
    }

    Map<String, Object> json() {
        return Json.map("mod", mod.id, "mixin", mixinClass, "handler", handlerName + handlerDesc, "kind", kindName(),
            "target", targetClass, "selector", selector, "declaredSelector", declaredSelector,
            "resolvedMethod", resolvedMethod, "hits", (long) hits, "optional", optional, "priority", (long) priority,
            "cancellable", cancellable, "site", (long) site, "note", refmapNote == null ? "" : refmapNote);
    }
}
