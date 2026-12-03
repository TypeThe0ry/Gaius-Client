package dev.gaius.browser.kernel.worldgen;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtIo;

/** Prints exact NBT vectors from the 26.3 vanilla CompoundTag and NbtIo implementations. */
public final class CompoundTagHashOrderVectors {
    private CompoundTagHashOrderVectors() {
    }

    public static void main(String[] args) throws Exception {
        emit("collision-tree", collisionKeys());
        emit("resize-boundary", resizeKeys());
    }

    private static String[] collisionKeys() {
        int[] masks = {31, 0, 16, 8, 24, 4, 20, 12, 28, 2, 18, 10};
        String[] keys = new String[masks.length];
        for (int index = 0; index < masks.length; index++) {
            StringBuilder key = new StringBuilder();
            for (int bit = 4; bit >= 0; bit--) {
                key.append((masks[index] & (1 << bit)) == 0 ? "Aa" : "BB");
            }
            keys[index] = key.toString();
        }
        return keys;
    }

    private static String[] resizeKeys() {
        String[] keys = new String[13];
        for (int index = 0; index < keys.length; index++) {
            keys[index] = String.format("key-%02d", index);
        }
        return keys;
    }

    private static void emit(String name, String[] inserted) throws Exception {
        CompoundTag compound = new CompoundTag();
        for (int index = 0; index < inserted.length; index++) {
            compound.putLongArray(inserted[index], new long[] {index});
        }
        List<String> order = new ArrayList<>(compound.keySet());
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        NbtIo.write(compound, new DataOutputStream(bytes));
        System.out.println(name + "\t" + String.join(",", inserted) + "\t" + String.join(",", order) + "\t"
                + hex(bytes.toByteArray()));
    }

    private static String hex(byte[] bytes) {
        char[] digits = "0123456789abcdef".toCharArray();
        StringBuilder result = new StringBuilder(bytes.length * 2);
        for (byte value : bytes) {
            result.append(digits[(value >>> 4) & 0x0f]).append(digits[value & 0x0f]);
        }
        return result.toString();
    }
}
