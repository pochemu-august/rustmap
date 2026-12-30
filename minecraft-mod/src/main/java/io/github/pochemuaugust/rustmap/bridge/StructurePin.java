package io.github.pochemuaugust.rustmap.bridge;

/**
 * Located Minecraft 26.4.1 structure or decorator feature candidate from the native Rust
 * {@code cubiomes}-ported seed engine, carrying variant flags and optional generation Y.
 */
public record StructurePin(int blockX, int blockZ, int kind, int variantFlags, int startY) {
    public static final int VILLAGE = 0;
    public static final int PILLAGER_OUTPOST = 1;
    public static final int DESERT_PYRAMID = 2;
    public static final int JUNGLE_TEMPLE = 3;
    public static final int SWAMP_HUT = 4;
    public static final int OCEAN_MONUMENT = 5;
    public static final int WOODLAND_MANSION = 6;
    public static final int ANCIENT_CITY = 7;
    public static final int NETHER_FORTRESS = 8;
    public static final int BASTION_REMNANT = 9;
    public static final int END_CITY = 10;
    public static final int STRONGHOLD = 11;
    public static final int TRIAL_CHAMBERS = 12;
    public static final int SHIPWRECK = 13;
    public static final int RUINED_PORTAL = 14;
    public static final int IGLOO = 15;
    public static final int BURIED_TREASURE = 16;
    public static final int MINESHAFT = 17;
    public static final int OCEAN_RUINS = 18;
    public static final int TRAIL_RUINS = 19;
    public static final int ABANDONED_CAMP = 20;
    public static final int AMETHYST_GEODE = 21;
    public static final int DESERT_WELL = 22;
    public static final int NETHER_FOSSIL = 23;
    public static final int END_CITY_SHIP = 24;
    public static final int END_GATEWAY = 25;

    public static final int KIND_COUNT = 26;
    public static final int ALL_MASK = (1 << KIND_COUNT) - 1;
    /** Clean default mask: all major structures ON, ultra-dense per-chunk Mineshaft/Geode/Fossil OFF until toggled. */
    public static final int DEFAULT_MASK =
            ALL_MASK & ~((1 << MINESHAFT) | (1 << AMETHYST_GEODE) | (1 << NETHER_FOSSIL));

    // Variant metadata flags unpacked from bits 8..15
    public static final int VARIANT_ABANDONED_VILLAGE = 1 << 0;
    public static final int VARIANT_IGLOO_BASEMENT = 1 << 1;
    public static final int VARIANT_PORTAL_GIANT = 1 << 2;
    public static final int VARIANT_PORTAL_UNDERGROUND = 1 << 3;
    public static final int VARIANT_END_SHIP = 1 << 4;
    public static final int VARIANT_MESA_MINESHAFT = 1 << 5;
    public static final int VARIANT_TREASURE_BASTION = 1 << 6;
    public static final int VARIANT_BEACHED_SHIPWRECK = 1 << 7;

    public static final int SURFACE_Y_NONE = Short.MIN_VALUE;

    /** Unpacks {@code (startY << 16) | (variantFlags << 8) | kind} from the 32-bit FFI field. */
    public static StructurePin fromPacked(int blockX, int blockZ, int packed) {
        int kind = packed & 0xFF;
        int flags = (packed >>> 8) & 0xFF;
        int startY = (short) (packed >>> 16);
        return new StructurePin(blockX, blockZ, kind, flags, startY);
    }

    public boolean hasStartY() {
        return this.startY != SURFACE_Y_NONE;
    }

    public boolean hasVariant(int flag) {
        return (this.variantFlags & flag) != 0;
    }

    public static int bit(int kind) {
        return 1 << kind;
    }

    /** Translation key for this structure kind. */
    public static String translationKey(int kind) {
        return switch (kind) {
            case VILLAGE -> "structure.rustmap.village";
            case PILLAGER_OUTPOST -> "structure.rustmap.outpost";
            case DESERT_PYRAMID -> "structure.rustmap.desert_pyramid";
            case JUNGLE_TEMPLE -> "structure.rustmap.jungle_temple";
            case SWAMP_HUT -> "structure.rustmap.swamp_hut";
            case OCEAN_MONUMENT -> "structure.rustmap.ocean_monument";
            case WOODLAND_MANSION -> "structure.rustmap.mansion";
            case ANCIENT_CITY -> "structure.rustmap.ancient_city";
            case NETHER_FORTRESS -> "structure.rustmap.nether_fortress";
            case BASTION_REMNANT -> "structure.rustmap.bastion";
            case END_CITY -> "structure.rustmap.end_city";
            case STRONGHOLD -> "structure.rustmap.stronghold";
            case TRIAL_CHAMBERS -> "structure.rustmap.trial_chambers";
            case SHIPWRECK -> "structure.rustmap.shipwreck";
            case RUINED_PORTAL -> "structure.rustmap.ruined_portal";
            case IGLOO -> "structure.rustmap.igloo";
            case BURIED_TREASURE -> "structure.rustmap.buried_treasure";
            case MINESHAFT -> "structure.rustmap.mineshaft";
            case OCEAN_RUINS -> "structure.rustmap.ocean_ruins";
            case TRAIL_RUINS -> "structure.rustmap.trail_ruins";
            case ABANDONED_CAMP -> "structure.rustmap.abandoned_camp";
            case AMETHYST_GEODE -> "structure.rustmap.amethyst_geode";
            case DESERT_WELL -> "structure.rustmap.desert_well";
            case NETHER_FOSSIL -> "structure.rustmap.nether_fossil";
            case END_CITY_SHIP -> "structure.rustmap.end_city_ship";
            case END_GATEWAY -> "structure.rustmap.end_gateway";
            default -> "structure.rustmap.unknown";
        };
    }

    /** Accent border ARGB color for this structure kind. */
    public static int accentColor(int kind) {
        return switch (kind) {
            case VILLAGE -> 0xFFE8B43C;
            case PILLAGER_OUTPOST -> 0xFFE05252;
            case DESERT_PYRAMID -> 0xFFF2D06B;
            case JUNGLE_TEMPLE -> 0xFF48C45E;
            case SWAMP_HUT -> 0xFFA264E0;
            case OCEAN_MONUMENT -> 0xFF3CCCE0;
            case WOODLAND_MANSION -> 0xFFC28258;
            case ANCIENT_CITY -> 0xFF3CA4CC;
            case NETHER_FORTRESS -> 0xFFD84646;
            case BASTION_REMNANT -> 0xFFE8B038;
            case END_CITY -> 0xFFB878D8;
            case STRONGHOLD -> 0xFF46D298;
            case TRIAL_CHAMBERS -> 0xFFE28442;
            case SHIPWRECK -> 0xFF68A6E8;
            case RUINED_PORTAL -> 0xFFB05EE8;
            case IGLOO -> 0xFFB8E6FF;
            case BURIED_TREASURE -> 0xFF38BDF8;
            case MINESHAFT -> 0xFFA8896C;
            case OCEAN_RUINS -> 0xFF2DD4BF;
            case TRAIL_RUINS -> 0xFFD97757;
            case ABANDONED_CAMP -> 0xFFF59E0B;
            case AMETHYST_GEODE -> 0xFFC084FC;
            case DESERT_WELL -> 0xFFEAB308;
            case NETHER_FOSSIL -> 0xFFE2E8F0;
            case END_CITY_SHIP -> 0xFFF472B6;
            case END_GATEWAY -> 0xFF34D399;
            default -> 0xFF94A6C2;
        };
    }

    /** Returns structure kinds valid in {@code dimensionId} (0=Overworld, 1=Nether, 2=End). */
    public static int[] kindsForDimension(int dimensionId) {
        return switch (dimensionId) {
            case 1 -> new int[]{NETHER_FORTRESS, BASTION_REMNANT, RUINED_PORTAL, NETHER_FOSSIL};
            case 2 -> new int[]{END_CITY_SHIP, END_CITY, END_GATEWAY};
            default -> new int[]{
                    VILLAGE,
                    PILLAGER_OUTPOST,
                    STRONGHOLD,
                    ANCIENT_CITY,
                    TRIAL_CHAMBERS,
                    WOODLAND_MANSION,
                    OCEAN_MONUMENT,
                    ABANDONED_CAMP,
                    TRAIL_RUINS,
                    DESERT_PYRAMID,
                    JUNGLE_TEMPLE,
                    SWAMP_HUT,
                    IGLOO,
                    BURIED_TREASURE,
                    SHIPWRECK,
                    OCEAN_RUINS,
                    RUINED_PORTAL,
                    DESERT_WELL,
                    MINESHAFT,
                    AMETHYST_GEODE
            };
        };
    }
}
