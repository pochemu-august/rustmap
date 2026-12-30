package io.github.pochemuaugust.rustmap.client;

import java.util.UUID;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;

/**
 * User-created persistent map waypoint with custom name, accent color, and Minecraft item icon.
 */
@Environment(EnvType.CLIENT)
public record Waypoint(
        String id,
        String name,
        String dimensionKey,
        int x,
        int y,
        int z,
        int color,
        int iconIndex,
        boolean visible
) {
    /** Number of preset Minecraft item icons available for custom waypoints. */
    public static final int PRESET_ICON_COUNT = 8;

    /** Preset accent colors (ARGB) available in the waypoint creation dialog. */
    public static final int[] PRESET_COLORS = {
            0xFF5EC28B, // Emerald
            0xFF4DA3FF, // Sky
            0xFFE8B43C, // Gold
            0xFFE05A5A, // Crimson
            0xFFA875F5, // Amethyst
            0xFF4AD4D4, // Cyan
            0xFFF08A4B, // Copper
            0xFFE2E8F0  // Silver
    };

    /** Lazily initialized so {@link Waypoint} can be deserialized before MC item components bind. */
    private static final class IconHolder {
        static final ItemStack[] ICONS = {
                new ItemStack(Items.NETHER_STAR),
                new ItemStack(Items.CAMPFIRE),
                new ItemStack(Items.CHEST),
                new ItemStack(Items.DIAMOND_PICKAXE),
                new ItemStack(Items.DIAMOND_SWORD),
                new ItemStack(Items.DIAMOND),
                new ItemStack(Items.OBSIDIAN),
                new ItemStack(Items.TORCH)
        };
    }

    public static ItemStack presetIcon(int index) {
        int safe = Math.max(0, Math.min(PRESET_ICON_COUNT - 1, index));
        return IconHolder.ICONS[safe];
    }

    public static Waypoint create(
            String name,
            String dimensionKey,
            int x,
            int y,
            int z,
            int color,
            int iconIndex
    ) {
        String cleanName = (name == null || name.isBlank()) ? "Waypoint" : name.trim();
        int safeIcon = Math.max(0, Math.min(PRESET_ICON_COUNT - 1, iconIndex));
        return new Waypoint(
                UUID.randomUUID().toString().substring(0, 8),
                cleanName,
                dimensionKey,
                x,
                y,
                z,
                color,
                safeIcon,
                true
        );
    }

    public Waypoint withVisible(boolean newVisible) {
        return new Waypoint(
                this.id,
                this.name,
                this.dimensionKey,
                this.x,
                this.y,
                this.z,
                this.color,
                this.iconIndex,
                newVisible
        );
    }

    public ItemStack iconStack() {
        return presetIcon(this.iconIndex);
    }
}
