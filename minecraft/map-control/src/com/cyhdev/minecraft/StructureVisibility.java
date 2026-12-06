package com.cyhdev.minecraft;

import java.io.IOException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Withholds saved structures whose bounds reach a chunk the map hides. A structure is read from its
 * visible start chunk, but its pieces can extend past the visibility limit, and its bounding box would
 * then describe hidden terrain. The test is the whole-chunk rule every other observation follows.
 * One instance serves one query and is used from one thread at a time.
 */
final class StructureVisibility {
    /** Widest bounds, in chunks per axis, that are checked; anything wider is withheld unchecked. */
    static final int MAX_CHUNK_SPAN = 32;
    /** Distinct chunks checked per query; each check reads 256 columns on the server thread. */
    static final int MAX_CHECKED_CHUNKS = 1024;

    @FunctionalInterface
    interface ChunkVisibility {
        boolean visible(int chunkX, int chunkZ) throws IOException;
    }

    /** {@code unchecked} means a structure was withheld without being checked, so results are incomplete. */
    record Shown(List<WorldProtocol.Structure> structures, boolean unchecked) {}

    private enum Decision { SHOWN, HIDDEN, UNCHECKED }

    private final ChunkVisibility visibility;
    private final Map<Long, Boolean> checked = new HashMap<>();

    StructureVisibility(ChunkVisibility visibility) {
        this.visibility = visibility;
    }

    Shown filter(List<WorldProtocol.Structure> structures) throws IOException {
        List<WorldProtocol.Structure> shown = new ArrayList<>(structures.size());
        boolean unchecked = false;
        for (WorldProtocol.Structure structure : structures) {
            switch (decide(structure)) {
                case SHOWN -> shown.add(structure);
                case HIDDEN -> { /* The map hides part of it. */ }
                case UNCHECKED -> unchecked = true;
            }
        }
        return new Shown(List.copyOf(shown), unchecked);
    }

    private Decision decide(WorldProtocol.Structure structure) throws IOException {
        int minX = Math.floorDiv(structure.min_x(), 16);
        int maxX = Math.floorDiv(structure.max_x(), 16);
        int minZ = Math.floorDiv(structure.min_z(), 16);
        int maxZ = Math.floorDiv(structure.max_z(), 16);
        if (maxX < minX || maxZ < minZ
                || (long) maxX - minX >= MAX_CHUNK_SPAN || (long) maxZ - minZ >= MAX_CHUNK_SPAN) {
            return Decision.UNCHECKED;
        }
        for (int z = minZ; z <= maxZ; z++) {
            for (int x = minX; x <= maxX; x++) {
                long key = ((long) x << 32) | (z & 0xFFFF_FFFFL);
                Boolean known = checked.get(key);
                if (known == null) {
                    if (checked.size() >= MAX_CHECKED_CHUNKS) return Decision.UNCHECKED;
                    known = visibility.visible(x, z);
                    checked.put(key, known);
                }
                if (!known) return Decision.HIDDEN;
            }
        }
        return Decision.SHOWN;
    }
}
