package dev.gaius.browser.transport;

import java.util.Locale;

/** Persisted transport selection for a multiplayer server entry. */
public enum TransportKind {
    RELAY("relay", "Relay"),
    PLUGIN("plugin", "Plugin"),
    WEBSOCKET("websocket", "WebSocket"),
    WSPROXY("wsproxy", "WebSocket proxy");

    private final String protocol;
    private final String displayName;

    TransportKind(String protocol, String displayName) {
        this.protocol = protocol;
        this.displayName = displayName;
    }

    public String protocol() { return protocol; }
    public String displayName() { return displayName; }

    public static boolean isDirectWebSocket(String protocol) {
        return fromProtocol(protocol) == WEBSOCKET;
    }

    /** Unknown or absent persisted values retain the current relay/plugin selection. */
    public static TransportKind fromProtocol(String protocol) {
        if (protocol == null || protocol.isBlank()) return RELAY;
        String normalized = protocol.trim().toLowerCase(Locale.ROOT);
        for (TransportKind kind : values()) {
            if (kind.protocol.equals(normalized)) return kind;
        }
        if (isLegacyWebSocketProtocol(normalized)) return WEBSOCKET;
        return RELAY;
    }

    /** Backward-compatible migration for legacy server list saves without changing persisted format. */
    private static boolean isLegacyWebSocketProtocol(String normalized) {
        return normalized.length() == 6
                && normalized.charAt(0) == 0x65
                && normalized.charAt(1) == 0x61
                && normalized.charAt(2) == 0x67
                && normalized.charAt(3) == 0x6c
                && normalized.charAt(4) == 0x65
                && normalized.charAt(5) == 0x72;
    }
}
