package com.cyhdev.minecraft;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.security.GeneralSecurityException;
import java.security.SecureRandom;
import java.util.ArrayList;
import java.util.HexFormat;
import java.util.List;
import java.util.Set;
import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;
import net.minecraft.world.level.biome.MultiNoiseBiomeSource;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterLists;
import net.minecraft.world.level.biome.TheEndBiomeSource;
import net.minecraft.world.level.border.WorldBorder;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.levelgen.NoiseBasedChunkGenerator;
import net.minecraft.world.level.levelgen.NoiseGeneratorSettings;
import net.minecraft.world.level.storage.LevelResource;
import org.bukkit.Bukkit;
import org.bukkit.World;
import org.bukkit.craftbukkit.CraftWorld;
import xyz.jpenilla.squaremap.api.SquaremapProvider;
import xyz.jpenilla.squaremap.api.WorldIdentifier;
import xyz.jpenilla.squaremap.common.data.MapWorldInternal;
import xyz.jpenilla.squaremap.common.visibilitylimit.VisibilityLimitImpl;

/** Version-locked read-only adapter. Bukkit does not expose effective presets or pending chunk holders. */
final class PredictionContext {
    enum Dimension { OVERWORLD, NETHER, END }

    /** What the live chunk-holder table says about one chunk, before saved regions are read. */
    enum HolderState {
        /** At least one column is outside squaremap's visibility limit or the world border. */
        EXCLUDED,
        /** No live or pending holder exists. */
        ABSENT,
        /** A loaded holder has reached full status. */
        GENERATED,
        /** A holder exists but is pending or partial. */
        UNKNOWN
    }

    private static final Set<String> END_BIOMES = Set.of("minecraft:the_end", "minecraft:end_highlands",
        "minecraft:end_midlands", "minecraft:small_end_islands", "minecraft:end_barrens");
    private final byte[] revisionKey = new byte[32];

    PredictionContext() { new SecureRandom().nextBytes(revisionKey); }

    static final class Unsupported extends IOException {
        private static final long serialVersionUID = 1L;
        Unsupported() { super("Unsupported prediction profile"); }
    }

    record Snapshot(String world, String worldId, long seed, String preset, String revision,
                    Path regionDirectory, PredictionPacks.Selection packs, PredictionVisibility.Policy visibility, List<HolderState> states) {
        @Override public String toString() { return "PredictionSnapshot[private profile]"; }
    }

    /** Call only on the main thread. The holder lookup does not create tickets or request chunk data. */
    Snapshot capture(World world, WorldProtocol.ProfileRequest request) throws Unsupported {
        try {
            if (!Bukkit.getMinecraftVersion().equals("26.3") || !(world instanceof CraftWorld craft)
                    || world.getGenerator() != null || world.getBiomeProvider() != null) throw new Unsupported();
            Dimension dimension = dimension(world.key().asString(), world.getEnvironment(), world.getMinHeight(),
                world.getMaxHeight(), request instanceof WorldProtocol.SeedProfile);
            var enabledPacks = Bukkit.getServer().getDatapackManager().getEnabledPacks();
            if (enabledPacks.isEmpty() || enabledPacks.size() > PredictionPacks.MAX_PACKS) throw new Unsupported();
            List<String> packNames = new ArrayList<>();
            for (var pack : enabledPacks) {
                if (!PredictionPacks.supportedName(pack.getName())) throw new Unsupported();
                packNames.add(pack.getName());
            }
            if (!packNames.contains("vanilla")) throw new Unsupported();
            packNames.sort(String::compareTo);
            var level = craft.getHandle();
            var generator = level.getChunkSource().getGenerator();
            if (!(generator instanceof NoiseBasedChunkGenerator noise)) throw new Unsupported();
            String preset = preset(dimension, noise);
            var mapped = SquaremapProvider.get().getWorldIfEnabled(WorldIdentifier.parse(request.world()));
            if (mapped.isEmpty() || !(mapped.get() instanceof MapWorldInternal mapWorld)) throw new Unsupported();
            var limits = mapWorld.visibilityLimit();
            if (limits.getShapes().size() > 64) throw new Unsupported();
            PredictionVisibility.Policy visibility;
            List<HolderState> states;
            switch (request) {
                case WorldProtocol.SeedProfile _ -> {
                    visibility = PredictionVisibility.capture(limits.getShapes(), level.getWorldBorder());
                    states = List.of();
                }
                case WorldProtocol.PredictionArea area -> {
                    visibility = null;
                    states = coverage(mapWorld, area);
                }
            }
            long seed = level.getSeed();
            String worldId = world.getUID().toString();
            // The keyed digest prevents the public revision from becoming a seed dictionary oracle.
            String revision = revision(request.world() + "\n" + worldId + "\n" + seed + "\n" + preset + "\n" + Bukkit.getVersion()
                + "\n" + String.join(",", packNames) + "\n" + System.identityHashCode(noise.generatorSettings().value())
                + "\n" + System.identityHashCode(noise.getBiomeSource()) + "\n" + System.identityHashCode(level.getChunkSource().randomState())
                + "\n" + System.identityHashCode(level.getServer().getResourceManager()) + "\n" + visibility);
            var packs = new PredictionPacks.Selection(level.getServer().getWorldPath(LevelResource.DATAPACK_DIR), List.copyOf(packNames));
            return new Snapshot(request.world(), worldId, seed, preset, revision, world.getWorldPath().resolve("region"), packs, visibility, states);
        } catch (LinkageError | RuntimeException error) {
            // An incompatible Paper/squaremap implementation must disable predictions, not guess its state.
            throw new Unsupported();
        }
    }

    /** The legacy coverage protocol remains Overworld-only; continuous tiles support all vanilla dimensions. */
    static Dimension dimension(String world, World.Environment environment, int minimum, int maximum,
                               boolean seedProfile) throws Unsupported {
        if (world.equals("minecraft:overworld") && environment == World.Environment.NORMAL && minimum == -64 && maximum == 320) {
            return Dimension.OVERWORLD;
        }
        if (seedProfile && minimum == 0 && maximum == 256) {
            if (world.equals("minecraft:the_nether") && environment == World.Environment.NETHER) return Dimension.NETHER;
            if (world.equals("minecraft:the_end") && environment == World.Environment.THE_END) return Dimension.END;
        }
        throw new Unsupported();
    }

    private static String preset(Dimension dimension, NoiseBasedChunkGenerator generator) throws Unsupported {
        var biomes = generator.getBiomeSource();
        switch (dimension) {
            case OVERWORLD -> {
                if (!(biomes instanceof MultiNoiseBiomeSource multi) || !multi.stable(MultiNoiseBiomeSourceParameterLists.OVERWORLD)) {
                    throw new Unsupported();
                }
                if (generator.stable(NoiseGeneratorSettings.OVERWORLD)) return "default";
                if (generator.stable(NoiseGeneratorSettings.LARGE_BIOMES)) return "large_biomes";
            }
            case NETHER -> {
                if (generator.stable(NoiseGeneratorSettings.NETHER) && biomes instanceof MultiNoiseBiomeSource multi
                        && multi.stable(MultiNoiseBiomeSourceParameterLists.NETHER)) return "nether";
            }
            case END -> {
                // The End source has no stable-preset method. Its exact built-in class and registered biome set are required.
                if (generator.stable(NoiseGeneratorSettings.END) && biomes.getClass() == TheEndBiomeSource.class
                        && biomes.possibleBiomes().stream().map(biome -> biome.unwrapKey()
                            .map(key -> key.identifier().toString()).orElse("")).collect(java.util.stream.Collectors.toSet()).equals(END_BIOMES)) {
                    return "end";
                }
            }
        }
        throw new Unsupported();
    }

    /**
     * Whether squaremap may show a whole chunk: every one of its 256 columns must pass the
     * world's visibility limit and lie inside the world border. Predictions and public
     * observations share this rule, so neither reveals terrain the map itself hides.
     * Call only on the main thread.
     */
    static boolean chunkVisible(MapWorldInternal mapWorld, int chunkX, int chunkZ) {
        return chunkVisible(mapWorld.visibilityLimit(), mapWorld.serverLevel().getWorldBorder(), chunkX, chunkZ);
    }

    static boolean chunkVisible(VisibilityLimitImpl limits, WorldBorder border, int chunkX, int chunkZ) {
        for (int blockZ = chunkZ * 16; blockZ < chunkZ * 16 + 16; blockZ++) {
            for (int blockX = chunkX * 16; blockX < chunkX * 16 + 16; blockX++) {
                if (!limits.shouldRenderColumn(blockX, blockZ) || !border.isWithinBounds(blockX, blockZ)) return false;
            }
        }
        return true;
    }

    /** Only the legacy area query inspects chunk holders; seed profiles never access them. */
    private static List<HolderState> coverage(MapWorldInternal mapWorld, WorldProtocol.PredictionArea request) {
        var holders = mapWorld.serverLevel().moonrise$getChunkTaskScheduler().chunkHolderManager;
        List<HolderState> states = new ArrayList<>(request.width() * request.height());
        for (int dz = 0; dz < request.height(); dz++) {
            for (int dx = 0; dx < request.width(); dx++) {
                int x = request.chunk_x() + dx;
                int z = request.chunk_z() + dz;
                if (!chunkVisible(mapWorld, x, z)) { states.add(HolderState.EXCLUDED); continue; }
                var holder = holders.getChunkHolder(x, z);
                if (holder == null) { states.add(HolderState.ABSENT); continue; }
                var chunk = holder.getCurrentChunk();
                states.add(chunk != null && chunk.getPersistedStatus() == ChunkStatus.FULL ? HolderState.GENERATED : HolderState.UNKNOWN);
            }
        }
        return List.copyOf(states);
    }

    String verifiedRevision(Snapshot snapshot, String packsFingerprint) throws Unsupported {
        return revision(snapshot.revision() + "\n" + packsFingerprint + "\n" + snapshot.visibility());
    }

    private String revision(String input) throws Unsupported {
        try {
            Mac mac = Mac.getInstance("HmacSHA256");
            mac.init(new SecretKeySpec(revisionKey, "HmacSHA256"));
            return HexFormat.of().formatHex(mac.doFinal(input.getBytes(StandardCharsets.UTF_8)));
        } catch (GeneralSecurityException error) { throw new Unsupported(); }
    }

    static List<WorldProtocol.Coverage> combine(WorldProtocol.PredictionArea request, Snapshot before, Snapshot after,
                                               List<Boolean> diskAbsent) throws Unsupported {
        requireSameProfile(before, after);
        List<WorldProtocol.Coverage> result = new ArrayList<>(diskAbsent.size());
        for (int i = 0; i < diskAbsent.size(); i++) {
            var state = combine(before.states().get(i), after.states().get(i), diskAbsent.get(i));
            result.add(new WorldProtocol.Coverage(request.chunk_x() + i % request.width(), request.chunk_z() + i / request.width(), state));
        }
        return List.copyOf(result);
    }

    /**
     * Merge the two holder observations that bracket the saved-region check. Exclusion
     * wins over everything, a generated sighting wins over absence, and only two absent
     * sightings around an absent saved entry prove the chunk was never generated.
     */
    static WorldProtocol.CoverageState combine(HolderState first, HolderState second, boolean diskAbsent) {
        return switch (first) {
            case EXCLUDED -> WorldProtocol.CoverageState.EXCLUDED;
            case GENERATED -> switch (second) {
                case EXCLUDED -> WorldProtocol.CoverageState.EXCLUDED;
                case ABSENT, GENERATED, UNKNOWN -> WorldProtocol.CoverageState.GENERATED;
            };
            case ABSENT -> switch (second) {
                case EXCLUDED -> WorldProtocol.CoverageState.EXCLUDED;
                case GENERATED -> WorldProtocol.CoverageState.GENERATED;
                case ABSENT -> diskAbsent ? WorldProtocol.CoverageState.UNGENERATED : WorldProtocol.CoverageState.UNKNOWN;
                case UNKNOWN -> WorldProtocol.CoverageState.UNKNOWN;
            };
            case UNKNOWN -> switch (second) {
                case EXCLUDED -> WorldProtocol.CoverageState.EXCLUDED;
                case GENERATED -> WorldProtocol.CoverageState.GENERATED;
                case ABSENT, UNKNOWN -> WorldProtocol.CoverageState.UNKNOWN;
            };
        };
    }

    static void requireSameProfile(Snapshot before, Snapshot after) throws Unsupported {
        if (!before.world().equals(after.world()) || !before.worldId().equals(after.worldId()) || !before.revision().equals(after.revision())
                || before.seed() != after.seed() || !before.preset().equals(after.preset())
                || !java.util.Objects.equals(before.visibility(), after.visibility())) throw new Unsupported();
    }
}
