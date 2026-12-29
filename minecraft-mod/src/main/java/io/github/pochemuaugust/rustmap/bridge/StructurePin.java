package io.github.pochemuaugust.rustmap.bridge;

/**
 * Located vanilla Minecraft 26.4.1 structure candidate from the native seed engine.
 */
public record StructurePin(int blockX, int blockZ, int kind) {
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

    public static final int KIND_COUNT = 16;
    public static final int ALL_MASK = (1 << KIND_COUNT) - 1;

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
            case END_CITY -> 0xFFE088F0;
            case STRONGHOLD -> 0xFF46D298;
            case TRIAL_CHAMBERS -> 0xFFE28442;
            case SHIPWRECK -> 0xFF68A6E8;
            case RUINED_PORTAL -> 0xFFB05EE8;
            case IGLOO -> 0xFFB8E6FF;
            default -> 0xFF94A6C2;
        };
    }

    /** Returns structure kinds valid in {@code dimensionId} (0=Overworld, 1=Nether, 2=End). */
    public static int[] kindsForDimension(int dimensionId) {
        return switch (dimensionId) {
            case 1 -> new int[]{NETHER_FORTRESS, BASTION_REMNANT, RUINED_PORTAL};
            case 2 -> new int[]{END_CITY};
            default -> new int[]{
                    VILLAGE,
                    PILLAGER_OUTPOST,
                    STRONGHOLD,
                    TRIAL_CHAMBERS,
                    ANCIENT_CITY,
                    WOODLAND_MANSION,
                    OCEAN_MONUMENT,
                    DESERT_PYRAMID,
                    JUNGLE_TEMPLE,
                    SWAMP_HUT,
                    IGLOO,
                    SHIPWRECK,
                    RUINED_PORTAL
            };
        };
    }
}
