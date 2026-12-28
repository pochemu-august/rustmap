package io.github.pochemuaugust.rustmap.bridge;

/**
 * Located vanilla Minecraft 26.4.1 structure candidate from the native seed engine.
 *
 * @param blockX world block X ({@code chunkX * 16 + 8})
 * @param blockZ world block Z ({@code chunkZ * 16 + 8})
 * @param kind   structure type id ({@code 0..=10})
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

    /** Short 1-2 character map badge label. */
    public String shortCode() {
        return switch (this.kind) {
            case VILLAGE -> "V";
            case PILLAGER_OUTPOST -> "P";
            case DESERT_PYRAMID -> "D";
            case JUNGLE_TEMPLE -> "J";
            case SWAMP_HUT -> "H";
            case OCEAN_MONUMENT -> "M";
            case WOODLAND_MANSION -> "W";
            case ANCIENT_CITY -> "A";
            case NETHER_FORTRESS -> "F";
            case BASTION_REMNANT -> "B";
            case END_CITY -> "E";
            default -> "?";
        };
    }

    /** Human-readable display name. */
    public String displayName() {
        return switch (this.kind) {
            case VILLAGE -> "Village";
            case PILLAGER_OUTPOST -> "Pillager Outpost";
            case DESERT_PYRAMID -> "Desert Pyramid";
            case JUNGLE_TEMPLE -> "Jungle Temple";
            case SWAMP_HUT -> "Swamp Hut";
            case OCEAN_MONUMENT -> "Ocean Monument";
            case WOODLAND_MANSION -> "Woodland Mansion";
            case ANCIENT_CITY -> "Ancient City";
            case NETHER_FORTRESS -> "Nether Fortress";
            case BASTION_REMNANT -> "Bastion Remnant";
            case END_CITY -> "End City";
            default -> "Structure";
        };
    }

    /** High-contrast ARGB pin fill color. */
    public int argbColor() {
        return switch (this.kind) {
            case VILLAGE -> 0xFFE8B43C;
            case PILLAGER_OUTPOST -> 0xFFD84A4A;
            case DESERT_PYRAMID -> 0xFFF2D06B;
            case JUNGLE_TEMPLE -> 0xFF42B854;
            case SWAMP_HUT -> 0xFF8C52CC;
            case OCEAN_MONUMENT -> 0xFF34C8D8;
            case WOODLAND_MANSION -> 0xFF8B5A3C;
            case ANCIENT_CITY -> 0xFF2E88A8;
            case NETHER_FORTRESS -> 0xFFB83232;
            case BASTION_REMNANT -> 0xFFD49A2A;
            case END_CITY -> 0xFFD878E8;
            default -> 0xFFFFFFFF;
        };
    }
}
