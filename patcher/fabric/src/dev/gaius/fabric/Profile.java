package dev.gaius.fabric;

import java.util.Map;
import java.util.TreeMap;

/** One game profile as seen by the weaver. */
final class Profile {
    final String name;
    final String minecraftVersion;
    /** Entry anchor: the entry bridge is called at every return of this method. owner/name/desc. */
    final String anchorOwner;
    final String anchorName;
    final String anchorDesc;

    Profile(String name, String mc, String anchorOwner, String anchorName, String anchorDesc) {
        this.name = name;
        this.minecraftVersion = mc;
        this.anchorOwner = anchorOwner;
        this.anchorName = anchorName;
        this.anchorDesc = anchorDesc;
    }

    static final Map<String, Profile> BUILTIN = new TreeMap<>();

    static {
        // Names are in the namespace of the Gaius client jar (official Mojang names), the same one the TeaVM build sees.
        BUILTIN.put("26.3", new Profile("26.3", "26.3", "net/minecraft/client/Minecraft", "<init>",
            "(Lnet/minecraft/client/main/GameConfig;)V"));
        for (String v : new String[] {"26.2", "1.21.11"}) {
            BUILTIN.put(v, new Profile(v, v, "net/minecraft/client/Minecraft", "<init>",
                "(Lnet/minecraft/client/main/GameConfig;)V"));
        }
    }

    String anchor() {
        return anchorOwner + "." + anchorName + anchorDesc;
    }

    static Profile of(String name, String mc, String anchor) {
        if (anchor == null) {
            Profile p = BUILTIN.get(name);
            if (p == null) {
                throw new IllegalArgumentException("profile " + name
                    + " has no built-in anchor (built-in profiles: 26.3, 26.2, 1.21.11; pass --anchor owner.method(desc))");
            }
            return mc == null ? p : new Profile(name, mc, p.anchorOwner, p.anchorName, p.anchorDesc);
        }
        int dot = anchor.indexOf('.');
        int paren = anchor.indexOf('(');
        if (dot < 0 || paren < dot) {
            throw new IllegalArgumentException("bad --anchor " + anchor);
        }
        return new Profile(name, mc == null ? name : mc, anchor.substring(0, dot).replace('.', '/'),
            anchor.substring(dot + 1, paren), anchor.substring(paren));
    }
}
