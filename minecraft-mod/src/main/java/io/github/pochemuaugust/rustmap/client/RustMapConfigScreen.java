package io.github.pochemuaugust.rustmap.client;

import com.mojang.blaze3d.platform.InputConstants;
import java.util.List;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonEvent;
import net.minecraft.client.resources.sounds.SimpleSoundInstance;
import net.minecraft.network.chat.Component;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.util.FormattedCharSequence;

/**
 * Obsidian Dark settings screen for RustMap, accessible both from Mod Menu and from the in-game
 * world map toolbar. Includes a clear accuracy disclaimer modal when enabling structure prediction.
 */
@Environment(EnvType.CLIENT)
public final class RustMapConfigScreen extends Screen {
    // Unified Obsidian Dark palette matching WorldMapScreen
    private static final int COL_PANEL_BG = 0xF20B0D12;
    private static final int COL_PANEL_HEADER = 0xF612151D;
    private static final int COL_BORDER = 0xFF232833;
    private static final int COL_BORDER_ACTIVE = 0xFF475266;
    private static final int COL_BTN_BG = 0xEA11141B;
    private static final int COL_BTN_HOVER = 0xF41B202A;
    private static final int COL_BTN_ACTIVE = 0xF41E2430;
    private static final int COL_TEXT_PRIMARY = 0xFFECEFF4;
    private static final int COL_TEXT_SECONDARY = 0xFF8892A2;
    private static final int COL_SWITCH_OFF = 0xFF1D222C;
    private static final int COL_SWITCH_ON = 0xFF16A34A;
    private static final int COL_KNOB_OFF = 0xFF667184;
    private static final int COL_KNOB_ON = 0xFFF8FAFC;
    private static final int COL_WARN_ACCENT = 0xFFE8B43C;

    private static final int ROW_H = 26;
    private static final int TOTAL_ROWS = 13;
    private static final int WARN_W = 310;
    private static final int WARN_H = 128;

    private final Screen parent;
    private final RustMapConfig config;
    private final Runnable onConfigUpdated;

    private int scrollOffset;
    private boolean disclaimerOpen;

    public RustMapConfigScreen(Screen parent, RustMapConfig config, Runnable onConfigUpdated) {
        super(Component.translatable("screen.rustmap.config_title"));
        this.parent = parent;
        this.config = config;
        this.onConfigUpdated = onConfigUpdated;
    }

    private void playClickSound() {
        if (this.config.enableUiSounds && this.minecraft != null) {
            this.minecraft.getSoundManager().play(
                    SimpleSoundInstance.forUI(SoundEvents.UI_BUTTON_CLICK)
            );
        }
    }

    @Override
    public void onClose() {
        this.config.save();
        if (this.onConfigUpdated != null) {
            this.onConfigUpdated.run();
        }
        if (this.minecraft != null) {
            this.minecraft.gui.setScreen(this.parent);
        }
    }

    @Override
    public void extractBackground(GuiGraphicsExtractor guiGraphics) {
        guiGraphics.fillGradient(0, 0, this.width, this.height, 0xF4080A0F, 0xFA0D1017);
    }

    private int panelWidth() {
        return Math.min(400, this.width - 24);
    }

    private int panelHeight() {
        return Math.min(370, this.height - 28);
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor guiGraphics) {
        int mouseX = guiGraphics.mouseX();
        int mouseY = guiGraphics.mouseY();

        int pw = panelWidth();
        int ph = panelHeight();
        int px = (this.width - pw) / 2;
        int py = (this.height - ph) / 2;

        drawGlassBox(guiGraphics, px, py, pw, ph, COL_PANEL_BG, COL_BORDER_ACTIVE);
        guiGraphics.fill(px + 1, py + 1, px + pw - 1, py + 28, COL_PANEL_HEADER);
        guiGraphics.fill(px + 1, py + 28, px + pw - 1, py + 29, COL_BORDER);
        guiGraphics.text(
                this.font,
                Component.translatable("screen.rustmap.config_title"),
                px + 12,
                py + 10,
                COL_TEXT_PRIMARY,
                true
        );

        int listTop = py + 34;
        int listBottom = py + ph - 36;
        int visibleRows = Math.max(1, (listBottom - listTop) / ROW_H);
        int maxScroll = Math.max(0, TOTAL_ROWS - visibleRows);
        this.scrollOffset = Math.max(0, Math.min(this.scrollOffset, maxScroll));

        int y = listTop;
        int endRow = Math.min(TOTAL_ROWS, this.scrollOffset + visibleRows);
        for (int row = this.scrollOffset; row < endRow; row++) {
            boolean hover = !this.disclaimerOpen
                    && isInside(mouseX, mouseY, px + 8, y, pw - 20, ROW_H - 2);
            renderSettingRow(guiGraphics, row, px + 8, y, pw - 20, ROW_H - 2, hover);
            y += ROW_H;
        }

        // Scrollbar if needed
        if (TOTAL_ROWS > visibleRows) {
            int trackX = px + pw - 7;
            int trackH = listBottom - listTop - 4;
            guiGraphics.fill(trackX, listTop + 2, trackX + 3, listTop + 2 + trackH, COL_SWITCH_OFF);
            int thumbH = Math.max(18, (trackH * visibleRows) / TOTAL_ROWS);
            int thumbY = listTop + 2 + ((trackH - thumbH) * this.scrollOffset) / Math.max(1, maxScroll);
            guiGraphics.fill(trackX, thumbY, trackX + 3, thumbY + thumbH, COL_BORDER_ACTIVE);
        }

        // Footer divider & Reset / Done buttons
        guiGraphics.fill(px + 1, listBottom + 2, px + pw - 1, listBottom + 3, COL_BORDER);
        int btnY = py + ph - 28;
        int btnW = 96;
        int resetX = px + 12;
        int doneX = px + pw - btnW - 12;

        boolean resetHover = !this.disclaimerOpen && isInside(mouseX, mouseY, resetX, btnY, btnW, 20);
        drawGlassBox(guiGraphics, resetX, btnY, btnW, 20,
                resetHover ? COL_BTN_HOVER : COL_BTN_BG, resetHover ? COL_BORDER_ACTIVE : COL_BORDER);
        Component resetLabel = Component.translatable("screen.rustmap.config_reset");
        guiGraphics.text(this.font, resetLabel, resetX + (btnW - this.font.width(resetLabel)) / 2,
                btnY + 6, COL_TEXT_SECONDARY, true);

        boolean doneHover = !this.disclaimerOpen && isInside(mouseX, mouseY, doneX, btnY, btnW, 20);
        drawGlassBox(guiGraphics, doneX, btnY, btnW, 20,
                doneHover ? COL_BTN_HOVER : COL_BTN_ACTIVE, doneHover ? COL_TEXT_PRIMARY : COL_BORDER_ACTIVE);
        Component doneLabel = Component.translatable("screen.rustmap.config_done");
        guiGraphics.text(this.font, doneLabel, doneX + (btnW - this.font.width(doneLabel)) / 2,
                btnY + 6, COL_TEXT_PRIMARY, true);

        if (this.disclaimerOpen) {
            renderDisclaimerModal(guiGraphics, mouseX, mouseY);
        }
    }

    private void renderSettingRow(
            GuiGraphicsExtractor guiGraphics,
            int row,
            int x,
            int y,
            int w,
            int h,
            boolean hover
    ) {
        if (hover) {
            guiGraphics.fill(x, y, x + w, y + h, COL_BTN_HOVER);
        }
        String labelKey;
        Boolean boolVal = null;
        String cycleVal = null;
        int accent = 0;

        switch (row) {
            case 0 -> {
                labelKey = "config.rustmap.structure_prediction";
                boolVal = this.config.enableStructurePrediction;
                accent = COL_WARN_ACCENT;
            }
            case 1 -> {
                labelKey = "config.rustmap.search_radius";
                cycleVal = (this.config.structureSearchRadius / 1000) + "k";
            }
            case 2 -> {
                labelKey = "config.rustmap.max_pins";
                cycleVal = Integer.toString(this.config.maxStructurePins);
            }
            case 3 -> {
                labelKey = "config.rustmap.terrain_view";
                boolVal = this.config.showTerrainView;
                accent = 0xFF22C55E;
            }
            case 4 -> {
                labelKey = "config.rustmap.real_chunks";
                boolVal = this.config.showRealChunks;
            }
            case 5 -> {
                labelKey = "config.rustmap.chunk_grid";
                boolVal = this.config.showChunkGrid;
            }
            case 6 -> {
                labelKey = "config.rustmap.slime_chunks";
                boolVal = this.config.showSlimeChunks;
            }
            case 7 -> {
                labelKey = "config.rustmap.spawn_marker";
                boolVal = this.config.showSpawn;
            }
            case 8 -> {
                labelKey = "config.rustmap.death_markers";
                boolVal = this.config.showDeaths;
            }
            case 9 -> {
                labelKey = "config.rustmap.show_details";
                boolVal = this.config.showDetails;
            }
            case 10 -> {
                labelKey = "config.rustmap.disk_cache";
                boolVal = this.config.enableDiskCache;
            }
            case 11 -> {
                labelKey = "config.rustmap.chunk_budget";
                cycleVal = this.config.chunkExtractionBudget + " / tick";
            }
            default -> {
                labelKey = "config.rustmap.ui_sounds";
                boolVal = this.config.enableUiSounds;
            }
        }

        if (accent != 0) {
            guiGraphics.fill(x, y + 4, x + 2, y + h - 4, accent);
        }
        guiGraphics.text(
                this.font,
                Component.translatable(labelKey),
                x + 8,
                y + 8,
                hover ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY,
                true
        );

        if (boolVal != null) {
            drawPillSwitch(guiGraphics, x + w - 26, y + 7, boolVal);
        } else if (cycleVal != null) {
            int cw = 64;
            int cx = x + w - cw - 4;
            drawGlassBox(guiGraphics, cx, y + 3, cw, h - 6, COL_BTN_BG,
                    hover ? COL_BORDER_ACTIVE : COL_BORDER);
            guiGraphics.text(this.font, cycleVal, cx + (cw - this.font.width(cycleVal)) / 2,
                    y + 8, COL_TEXT_PRIMARY, true);
        }
    }

    private void renderDisclaimerModal(GuiGraphicsExtractor guiGraphics, int mouseX, int mouseY) {
        guiGraphics.fill(0, 0, this.width, this.height, 0xA804060A);
        int x = (this.width - WARN_W) / 2;
        int y = (this.height - WARN_H) / 2;

        drawGlassBox(guiGraphics, x, y, WARN_W, WARN_H, COL_PANEL_BG, COL_WARN_ACCENT);
        guiGraphics.fill(x + 1, y + 1, x + WARN_W - 1, y + 22, COL_PANEL_HEADER);
        guiGraphics.fill(x + 1, y + 22, x + WARN_W - 1, y + 23, COL_BORDER);
        guiGraphics.text(
                this.font,
                Component.translatable("screen.rustmap.struct_warn_title"),
                x + 10,
                y + 7,
                COL_WARN_ACCENT,
                true
        );

        List<FormattedCharSequence> lines = this.font.split(
                Component.translatable("screen.rustmap.struct_warn_body"),
                WARN_W - 20
        );
        int ty = y + 30;
        for (FormattedCharSequence line : lines) {
            guiGraphics.text(this.font, line, x + 10, ty, COL_TEXT_PRIMARY, false);
            ty += 11;
        }

        int btnY = y + WARN_H - 28;
        int btnW = (WARN_W - 30) / 2;
        boolean okHover = isInside(mouseX, mouseY, x + 10, btnY, btnW, 20);
        drawGlassBox(guiGraphics, x + 10, btnY, btnW, 20,
                okHover ? COL_BTN_HOVER : COL_BTN_ACTIVE, okHover ? COL_WARN_ACCENT : COL_BORDER_ACTIVE);
        Component okLabel = Component.translatable("screen.rustmap.struct_warn_confirm");
        guiGraphics.text(this.font, okLabel, x + 10 + (btnW - this.font.width(okLabel)) / 2,
                btnY + 6, COL_TEXT_PRIMARY, true);

        int cancelX = x + 20 + btnW;
        boolean cancelHover = isInside(mouseX, mouseY, cancelX, btnY, btnW, 20);
        drawGlassBox(guiGraphics, cancelX, btnY, btnW, 20,
                cancelHover ? COL_BTN_HOVER : COL_BTN_BG, cancelHover ? COL_BORDER_ACTIVE : COL_BORDER);
        Component cancelLabel = Component.translatable("screen.rustmap.wp_cancel");
        guiGraphics.text(this.font, cancelLabel, cancelX + (btnW - this.font.width(cancelLabel)) / 2,
                btnY + 6, COL_TEXT_SECONDARY, true);
    }

    @Override
    public boolean mouseClicked(MouseButtonEvent event, boolean isDoubleClick) {
        if (!event.isLeftMouse()) {
            return super.mouseClicked(event, isDoubleClick);
        }
        double mx = event.x();
        double my = event.y();

        if (this.disclaimerOpen) {
            int x = (this.width - WARN_W) / 2;
            int y = (this.height - WARN_H) / 2;
            int btnY = y + WARN_H - 28;
            int btnW = (WARN_W - 30) / 2;
            if (isInside(mx, my, x + 10, btnY, btnW, 20)) {
                playClickSound();
                this.config.enableStructurePrediction = true;
                this.config.structureDisclaimerAccepted = true;
                this.config.save();
                this.disclaimerOpen = false;
                return true;
            }
            if (isInside(mx, my, x + 20 + btnW, btnY, btnW, 20)
                    || !isInside(mx, my, x, y, WARN_W, WARN_H)) {
                playClickSound();
                this.disclaimerOpen = false;
                return true;
            }
            return true;
        }

        int pw = panelWidth();
        int ph = panelHeight();
        int px = (this.width - pw) / 2;
        int py = (this.height - ph) / 2;

        int btnY = py + ph - 28;
        int btnW = 96;
        if (isInside(mx, my, px + 12, btnY, btnW, 20)) {
            playClickSound();
            this.config.resetDefaults();
            return true;
        }
        if (isInside(mx, my, px + pw - btnW - 12, btnY, btnW, 20)) {
            playClickSound();
            onClose();
            return true;
        }

        int listTop = py + 34;
        int listBottom = py + ph - 36;
        if (mx >= px + 8 && mx < px + pw - 12 && my >= listTop && my < listBottom) {
            int row = this.scrollOffset + (int) ((my - listTop) / ROW_H);
            if (row >= 0 && row < TOTAL_ROWS) {
                playClickSound();
                toggleRow(row);
                return true;
            }
        }
        return super.mouseClicked(event, isDoubleClick);
    }

    private void toggleRow(int row) {
        switch (row) {
            case 0 -> {
                if (this.config.enableStructurePrediction) {
                    this.config.enableStructurePrediction = false;
                    this.config.save();
                } else {
                    // Always show clear disclaimer when enabling structure prediction
                    this.disclaimerOpen = true;
                }
            }
            case 1 -> {
                this.config.structureSearchRadius = RustMapConfig.nextOption(
                        this.config.structureSearchRadius, RustMapConfig.RADIUS_OPTIONS);
                this.config.save();
            }
            case 2 -> {
                this.config.maxStructurePins = RustMapConfig.nextOption(
                        this.config.maxStructurePins, RustMapConfig.MAX_PINS_OPTIONS);
                this.config.save();
            }
            case 3 -> {
                this.config.showTerrainView = !this.config.showTerrainView;
                this.config.save();
            }
            case 4 -> {
                this.config.showRealChunks = !this.config.showRealChunks;
                this.config.save();
            }
            case 5 -> {
                this.config.showChunkGrid = !this.config.showChunkGrid;
                this.config.save();
            }
            case 6 -> {
                this.config.showSlimeChunks = !this.config.showSlimeChunks;
                this.config.save();
            }
            case 7 -> {
                this.config.showSpawn = !this.config.showSpawn;
                this.config.save();
            }
            case 8 -> {
                this.config.showDeaths = !this.config.showDeaths;
                this.config.save();
            }
            case 9 -> {
                this.config.showDetails = !this.config.showDetails;
                this.config.save();
            }
            case 10 -> {
                this.config.enableDiskCache = !this.config.enableDiskCache;
                this.config.save();
            }
            case 11 -> {
                this.config.chunkExtractionBudget = RustMapConfig.nextOption(
                        this.config.chunkExtractionBudget, RustMapConfig.CHUNK_BUDGET_OPTIONS);
                this.config.save();
            }
            case 12 -> {
                this.config.enableUiSounds = !this.config.enableUiSounds;
                this.config.save();
            }
            default -> {
            }
        }
    }

    @Override
    public boolean mouseScrolled(double mouseX, double mouseY, double scrollX, double scrollY) {
        if (!this.disclaimerOpen && scrollY != 0.0) {
            this.scrollOffset = Math.max(0, this.scrollOffset - (int) Math.signum(scrollY));
            return true;
        }
        return super.mouseScrolled(mouseX, mouseY, scrollX, scrollY);
    }

    @Override
    public boolean keyPressed(KeyEvent event) {
        if (event.key() == InputConstants.KEY_ESCAPE) {
            if (this.disclaimerOpen) {
                this.disclaimerOpen = false;
                return true;
            }
            onClose();
            return true;
        }
        return super.keyPressed(event);
    }

    private static void drawPillSwitch(GuiGraphicsExtractor guiGraphics, int x, int y, boolean on) {
        int track = on ? COL_SWITCH_ON : COL_SWITCH_OFF;
        int border = on ? COL_BORDER_ACTIVE : COL_BORDER;
        drawGlassBox(guiGraphics, x, y, 20, 10, track, border);
        int knobX = on ? (x + 11) : (x + 2);
        int knobColor = on ? COL_KNOB_ON : COL_KNOB_OFF;
        guiGraphics.fill(knobX, y + 2, knobX + 7, y + 8, knobColor);
    }

    private static void drawGlassBox(
            GuiGraphicsExtractor guiGraphics,
            int x,
            int y,
            int w,
            int h,
            int bg,
            int border
    ) {
        guiGraphics.fill(x, y, x + w, y + h, border);
        guiGraphics.fill(x + 1, y + 1, x + w - 1, y + h - 1, bg);
    }

    private static boolean isInside(double mx, double my, int x, int y, int w, int h) {
        return mx >= x && mx < x + w && my >= y && my < y + h;
    }
}
