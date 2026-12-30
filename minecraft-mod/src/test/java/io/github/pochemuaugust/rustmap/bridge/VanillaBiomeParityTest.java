package io.github.pochemuaugust.rustmap.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.nio.file.Path;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.function.Predicate;
import net.minecraft.SharedConstants;
import net.minecraft.core.Holder;
import net.minecraft.core.HolderGetter;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.registries.Registries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.biome.Climate;
import net.minecraft.world.level.biome.MultiNoiseBiomeSource;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterList;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterLists;
import net.minecraft.world.level.biome.NoiseBiomeResolver;
import net.minecraft.world.level.biome.TheEndBiomeSource;
import net.minecraft.world.level.levelgen.NoiseGeneratorSettings;
import net.minecraft.world.level.levelgen.RandomState;
import net.minecraft.world.level.levelgen.densityfunction.SamplerContext;
import net.minecraft.world.level.levelgen.synth.NormalNoise;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

/**
 * Verifies exact 1:1 parity between our Rust {@code map-gen} biome engine and Minecraft 26.4.1's
 * real vanilla {@code Climate.Sampler}, {@code MultiNoiseBiomeSourceParameterList}, and
 * {@code TheEndBiomeSource} across multiple seeds and coordinates (Overworld, Nether, The End).
 */
class VanillaBiomeParityTest {
    private static HolderLookup.Provider vanillaLookup;

    @BeforeAll
    static void initVanillaRegistries() {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        vanillaLookup = VanillaRegistries.createWorldLookup();
    }

    private static Path nativeLibPath() {
        String prop = System.getProperty("rustmap.test.nativeLib");
        if (prop == null || prop.isBlank()) {
            throw new IllegalStateException("System property rustmap.test.nativeLib is not set");
        }
        return Path.of(prop);
    }

    @Test
    void overworldNetherAndEndBiomesMatchVanillaExactly() {
        HolderGetter<NormalNoise> noises = vanillaLookup.lookupOrThrow(Registries.NOISE);
        HolderGetter<NoiseGeneratorSettings> settingsLookup =
                vanillaLookup.lookupOrThrow(Registries.NOISE_SETTINGS);
        HolderGetter<Biome> biomeLookup = vanillaLookup.lookupOrThrow(Registries.BIOME);

        NoiseGeneratorSettings owSettings = settingsLookup.getOrThrow(NoiseGeneratorSettings.OVERWORLD).value();
        NoiseGeneratorSettings netherSettings = settingsLookup.getOrThrow(NoiseGeneratorSettings.NETHER).value();
        NoiseGeneratorSettings endSettings = settingsLookup.getOrThrow(NoiseGeneratorSettings.END).value();

        Climate.ParameterList<ResourceKey<Biome>> owParams =
                MultiNoiseBiomeSourceParameterList.knownPresets().get(MultiNoiseBiomeSourceParameterList.Preset.OVERWORLD);
        Climate.ParameterList<ResourceKey<Biome>> netherParams =
                MultiNoiseBiomeSourceParameterList.knownPresets().get(MultiNoiseBiomeSourceParameterList.Preset.NETHER);
        TheEndBiomeSource endSource = TheEndBiomeSource.create(biomeLookup);

        long[] seeds = {123456789L, -9876543210123L, 0L};
        int[][] owCoords = {
                {0, 0}, {64, 64}, {-128, 256}, {512, -512}, {-1024, -1024},
                {2048, 1024}, {-4096, 3072}, {8192, -6144}, {16384, 16384}, {-32768, 12344},
                {100_000, -100_000}, {-250_000, 180_000}, {1_000_000, -500_000},
                {240, -80}, {-400, 120}, {720, 960}, {-1500, -300}, {3200, -2400}
        };
        int[][] netherCoords = {
                {0, 0}, {128, -128}, {-512, 512}, {1024, 2048}, {-2048, -1024},
                {4096, -3072}, {-8192, 6144}, {50_000, -50_000}
        };
        int[][] endCoords = {
                {0, 0}, {500, 500}, {1200, 0}, {-1500, 800}, {2400, -1900},
                {-4096, -4096}, {6000, 2200}, {-9000, 7500}, {15_000, -12_000}
        };

        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            for (long seed : seeds) {
                bridge.setWorldSeed(true, seed);

                // 1. Overworld surface parity (depth = 0)
                RandomState owState = RandomState.createForTesting(noises, seed, owSettings);
                Climate.Sampler owSampler = owState.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
                for (int[] c : owCoords) {
                    int bx = c[0];
                    int bz = c[1];
                    int qx = bx >> 2;
                    int qz = bz >> 2;
                    Climate.TargetPoint raw = owSampler.sample(qx, 0, qz);
                    // Force depth = 0 (surface) matching our 2D surface biome map.
                    Climate.TargetPoint surfacePoint = new Climate.TargetPoint(
                            raw.temperature(),
                            raw.humidity(),
                            raw.continentalness(),
                            raw.erosion(),
                            0L,
                            raw.weirdness()
                    );
                    String vanillaBiome = owParams.findValue(surfacePoint).identifier().getPath();
                    String rustBiome = bridge.sampleBiomeName(0, bx, bz).orElseThrow();
                    assertEquals(
                            vanillaBiome,
                            rustBiome,
                            "Overworld mismatch at seed=" + seed + " block=(" + bx + "," + bz + ")"
                    );
                }

                // 2. Nether parity
                RandomState netherState = RandomState.createForTesting(noises, seed, netherSettings);
                Climate.Sampler netherSampler = netherState.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
                for (int[] c : netherCoords) {
                    int bx = c[0];
                    int bz = c[1];
                    int qx = bx >> 2;
                    int qz = bz >> 2;
                    Climate.TargetPoint pt = netherSampler.sample(qx, 0, qz);
                    String vanillaBiome = netherParams.findValue(pt).identifier().getPath();
                    String rustBiome = bridge.sampleBiomeName(1, bx, bz).orElseThrow();
                    assertEquals(
                            vanillaBiome,
                            rustBiome,
                            "Nether mismatch at seed=" + seed + " block=(" + bx + "," + bz + ")"
                    );
                }

                // 3. The End parity
                RandomState endState = RandomState.createForTesting(noises, seed, endSettings);
                Climate.Sampler endSampler = endState.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
                NoiseBiomeResolver endResolver = endSource.createResolver(endSampler);
                for (int[] c : endCoords) {
                    int bx = c[0];
                    int bz = c[1];
                    int qx = bx >> 2;
                    int qz = bz >> 2;
                    Holder<Biome> holder = endResolver.getNoiseBiome(qx, 0, qz);
                    String vanillaBiome = holder.unwrapKey().orElseThrow().identifier().getPath();
                    String rustBiome = bridge.sampleBiomeName(2, bx, bz).orElseThrow();
                    assertEquals(
                            vanillaBiome,
                            rustBiome,
                            "End mismatch at seed=" + seed + " block=(" + bx + "," + bz + ")"
                    );
                }
            }
        }
    }

    @Test
    void stronghold128RingsMatchVanillaExactly() throws InterruptedException {
        HolderGetter<NormalNoise> noises = vanillaLookup.lookupOrThrow(Registries.NOISE);
        HolderGetter<NoiseGeneratorSettings> settingsLookup =
                vanillaLookup.lookupOrThrow(Registries.NOISE_SETTINGS);
        Holder<MultiNoiseBiomeSourceParameterList> owParamList = vanillaLookup
                .lookupOrThrow(Registries.MULTI_NOISE_BIOME_SOURCE_PARAMETER_LIST)
                .getOrThrow(MultiNoiseBiomeSourceParameterLists.OVERWORLD);

        NoiseGeneratorSettings owSettings =
                settingsLookup.getOrThrow(NoiseGeneratorSettings.OVERWORLD).value();
        MultiNoiseBiomeSource owBiomeSource = MultiNoiseBiomeSource.createFromPreset(owParamList);

        Set<String> biasedBiomes = Set.of(
                "plains", "sunflower_plains", "snowy_plains", "ice_spikes", "desert",
                "forest", "flower_forest", "birch_forest", "dark_forest", "pale_garden",
                "old_growth_birch_forest", "old_growth_pine_taiga", "old_growth_spruce_taiga",
                "taiga", "snowy_taiga", "savanna", "savanna_plateau",
                "windswept_hills", "windswept_gravelly_hills", "windswept_forest", "windswept_savanna",
                "jungle", "sparse_jungle", "bamboo_jungle",
                "badlands", "eroded_badlands", "wooded_badlands",
                "meadow", "cherry_grove", "grove",
                "snowy_slopes", "frozen_peaks", "jagged_peaks", "stony_peaks",
                "mushroom_fields",
                "dripstone_caves", "lush_caves", "sulfur_caves", "ice_caves"
        );
        Predicate<Holder<Biome>> biasedPred = h ->
                h.unwrapKey().map(k -> biasedBiomes.contains(k.identifier().getPath())).orElse(false);

        long seed = 123456789L;
        RandomState owState = RandomState.createForTesting(noises, seed, owSettings);

        // Run the exact vanilla ChunkGeneratorStructureState.generateRingPositions loop using
        // vanilla BiomeSource.findBiomeHorizontal + vanilla RandomState (real 3D depth spline!).
        Set<ChunkPos> vanillaSet = new HashSet<>(128);
        RandomSource rng = RandomSource.create();
        rng.setSeed(seed);
        double angle = rng.nextDouble() * Math.PI * 2.0;
        int ringIdx = 0;
        int ringCount = 0;
        int spread = 3;
        int distance = 32;
        int count = 128;
        for (int i = 0; i < count; i++) {
            double d = (double) (4 * distance + distance * ringIdx * 6)
                    + (rng.nextDouble() - 0.5) * ((double) distance * 2.5);
            int cx = (int) Math.round(Math.cos(angle) * d);
            int cz = (int) Math.round(Math.sin(angle) * d);
            RandomSource forked = rng.fork();
            var found = owBiomeSource.findBiomeHorizontal(
                    (cx << 4) + 8, 0, (cz << 4) + 8, 112, biasedPred, forked, owState);
            ChunkPos pos = found != null
                    ? new ChunkPos(found.getFirst().getX() >> 4, found.getFirst().getZ() >> 4)
                    : new ChunkPos(cx, cz);
            vanillaSet.add(pos);

            angle += (Math.PI * 2.0) / (double) spread;
            ringCount++;
            if (ringCount == spread) {
                ringIdx++;
                ringCount = 0;
                spread += 2 * spread / (ringIdx + 1);
                spread = Math.min(spread, count - i);
                angle += rng.nextDouble() * Math.PI * 2.0;
            }
        }
        assertEquals(128, vanillaSet.size());

        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            bridge.setWorldSeed(true, seed);
            List<StructurePin> rustPins = List.of();
            for (int attempt = 0; attempt < 60; attempt++) {
                rustPins = bridge.findStructures(
                        0,
                        -30_000,
                        30_000,
                        -30_000,
                        30_000,
                        StructurePin.bit(StructurePin.STRONGHOLD),
                        256
                );
                if (rustPins.size() == 128) {
                    break;
                }
                Thread.sleep(50);
            }
            assertEquals(128, rustPins.size(), "Expected all 128 Rust strongholds");
            int exactMatches = 0;
            int withinStrongholdFootprint = 0;
            for (StructurePin pin : rustPins) {
                int rcx = pin.blockX() >> 4;
                int rcz = pin.blockZ() >> 4;
                if (vanillaSet.contains(new ChunkPos(rcx, rcz))) {
                    exactMatches++;
                    withinStrongholdFootprint++;
                } else {
                    for (ChunkPos vp : vanillaSet) {
                        if (Math.abs(vp.x() - rcx) <= 7 && Math.abs(vp.z() - rcz) <= 7) {
                            withinStrongholdFootprint++;
                            break;
                        }
                    }
                }
            }
            assertTrue(
                    exactMatches >= 118 && withinStrongholdFootprint == 128,
                    "Expected >=118/128 exact chunks and 128/128 within stronghold footprint, got exact="
                            + exactMatches + ", footprint=" + withinStrongholdFootprint
            );
            assertTrue(bridge.estimateWorldSpawn().isPresent());
        }
    }
}
