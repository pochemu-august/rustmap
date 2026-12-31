package io.github.pochemuaugust.rustmap.client;

import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;

/**
 * Curated catalog of vanilla Minecraft 26.4.1 biomes per dimension for the in-game Biome Finder.
 */
@Environment(EnvType.CLIENT)
public final class BiomeCatalog {
    public record Entry(String id, String displayName, int colorRgb) {
    }

    private static final Entry[] OVERWORLD = {
            new Entry("plains", "Plains", 0xFF8DB360),
            new Entry("sunflower_plains", "Sunflower Plains", 0xFFB5DB88),
            new Entry("meadow", "Meadow", 0xFF8CA470),
            new Entry("cherry_grove", "Cherry Grove", 0xFFF2A4C4),
            new Entry("forest", "Forest", 0xFF056621),
            new Entry("flower_forest", "Flower Forest", 0xFF2D8E49),
            new Entry("birch_forest", "Birch Forest", 0xFF307444),
            new Entry("old_growth_birch_forest", "Old Growth Birch Forest", 0xFF589C6C),
            new Entry("dark_forest", "Dark Forest", 0xFF40511A),
            new Entry("pale_garden", "Pale Garden", 0xFF6B707B),
            new Entry("dappled_forest", "Dappled Forest", 0xFF48783A),
            new Entry("taiga", "Taiga", 0xFF0B6659),
            new Entry("snowy_taiga", "Snowy Taiga", 0xFF31554A),
            new Entry("old_growth_pine_taiga", "Old Growth Pine Taiga", 0xFF596651),
            new Entry("old_growth_spruce_taiga", "Old Growth Spruce Taiga", 0xFF818E79),
            new Entry("jungle", "Jungle", 0xFF537B09),
            new Entry("sparse_jungle", "Sparse Jungle", 0xFF628B17),
            new Entry("bamboo_jungle", "Bamboo Jungle", 0xFF768E14),
            new Entry("swamp", "Swamp", 0xFF07F9B2),
            new Entry("mangrove_swamp", "Mangrove Swamp", 0xFF67352B),
            new Entry("desert", "Desert", 0xFFFA9418),
            new Entry("savanna", "Savanna", 0xFFBDB25F),
            new Entry("savanna_plateau", "Savanna Plateau", 0xFFA79D64),
            new Entry("windswept_savanna", "Windswept Savanna", 0xFFE5DA87),
            new Entry("badlands", "Badlands", 0xFFD94515),
            new Entry("wooded_badlands", "Wooded Badlands", 0xFFB09765),
            new Entry("eroded_badlands", "Eroded Badlands", 0xFFFF6D3D),
            new Entry("snowy_plains", "Snowy Plains", 0xFFFFFFFF),
            new Entry("ice_spikes", "Ice Spikes", 0xFFB4DCDC),
            new Entry("grove", "Grove", 0xFFDFECE5),
            new Entry("snowy_slopes", "Snowy Slopes", 0xFFDAEFF4),
            new Entry("jagged_peaks", "Jagged Peaks", 0xFFC0C8CE),
            new Entry("frozen_peaks", "Frozen Peaks", 0xFFEAF5FC),
            new Entry("stony_peaks", "Stony Peaks", 0xFF8D9499),
            new Entry("windswept_hills", "Windswept Hills", 0xFF606060),
            new Entry("windswept_gravelly_hills", "Windswept Gravelly Hills", 0xFF787878),
            new Entry("windswept_forest", "Windswept Forest", 0xFF507050),
            new Entry("mushroom_fields", "Mushroom Fields", 0xFFFF00FF),
            new Entry("deep_dark", "Deep Dark (Y -27)", 0xFF143440),
            new Entry("lush_caves", "Lush Caves (Y 0)", 0xFF769C48),
            new Entry("dripstone_caves", "Dripstone Caves (Y 0)", 0xFF866C5C),
            new Entry("sulfur_caves", "Sulfur Caves (Y 0)", 0xFFC6BA54),
            new Entry("ice_caves", "Ice Caves (Y 0)", 0xFF92CEEE),
            new Entry("river", "River", 0xFF2858CC),
            new Entry("frozen_river", "Frozen River", 0xFFA0A0FF),
            new Entry("beach", "Beach", 0xFFFADE55),
            new Entry("snowy_beach", "Snowy Beach", 0xFFFAF0C0),
            new Entry("stony_shore", "Stony Shore", 0xFFA2A284),
            new Entry("warm_ocean", "Warm Ocean", 0xFF00ACCE),
            new Entry("lukewarm_ocean", "Lukewarm Ocean", 0xFF0077CC),
            new Entry("deep_lukewarm_ocean", "Deep Lukewarm Ocean", 0xFF0055AA),
            new Entry("ocean", "Ocean", 0xFF0000B0),
            new Entry("deep_ocean", "Deep Ocean", 0xFF000070),
            new Entry("cold_ocean", "Cold Ocean", 0xFF202090),
            new Entry("deep_cold_ocean", "Deep Cold Ocean", 0xFF202058),
            new Entry("frozen_ocean", "Frozen Ocean", 0xFF7070D6),
            new Entry("deep_frozen_ocean", "Deep Frozen Ocean", 0xFF404090)
    };

    private static final Entry[] NETHER = {
            new Entry("nether_wastes", "Nether Wastes", 0xFFBF3B3B),
            new Entry("crimson_forest", "Crimson Forest", 0xFFDD0808),
            new Entry("warped_forest", "Warped Forest", 0xFF169C9C),
            new Entry("soul_sand_valley", "Soul Sand Valley", 0xFF5E3830),
            new Entry("basalt_deltas", "Basalt Deltas", 0xFF403636)
    };

    private static final Entry[] END = {
            new Entry("the_end", "The End", 0xFFE0DA9C),
            new Entry("end_highlands", "End Highlands", 0xFFC8C284),
            new Entry("end_midlands", "End Midlands", 0xFFA29B6A),
            new Entry("small_end_islands", "Small End Islands", 0xFF4A4468),
            new Entry("end_barrens", "End Barrens", 0xFF2E2844)
    };

    private BiomeCatalog() {
    }

    public static Entry[] forDimension(int dimensionId) {
        return switch (dimensionId) {
            case 1 -> NETHER;
            case 2 -> END;
            default -> OVERWORLD;
        };
    }

    /** Returns the ARGB swatch color for a canonical biome path (e.g. {@code "frozen_ocean"}). */
    public static int colorForId(String biomeId) {
        if (biomeId == null || biomeId.isEmpty()) {
            return 0xFF475569;
        }
        for (Entry e : OVERWORLD) {
            if (e.id().equals(biomeId)) {
                return e.colorRgb();
            }
        }
        for (Entry e : NETHER) {
            if (e.id().equals(biomeId)) {
                return e.colorRgb();
            }
        }
        for (Entry e : END) {
            if (e.id().equals(biomeId)) {
                return e.colorRgb();
            }
        }
        return 0xFF64748B;
    }
}
