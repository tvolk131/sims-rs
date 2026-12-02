//! The camera strip and its album button.

use super::*;

impl Hud {
    /// Current native Camera Mode settings (`SnapshotSize`, `SnapshotQuality`,
    /// `album_enabled`, `quick_tips`).
    pub fn camera_state(&self) -> CameraState {
        let mut state = self.camera_state;
        state.album_enabled = self.album_button_enabled;
        state.quick_tips = self.controls.options.play.quick_tips;
        state
    }

    /// Mutable access to the Camera Mode settings (for tests or Quick Tips overrides).
    pub fn camera_state_mut(&mut self) -> &mut CameraState {
        &mut self.camera_state
    }

    /// Active native `cWinCamera` panel controller.
    pub fn camera_panel(&self) -> &CameraPanel {
        &self.camera_panel
    }

    /// Loaded `STR# 140` Camera Mode strings (button coordinates, tooltips, Quick Tips).
    pub fn camera_strings(&self) -> &CameraStrings {
        &self.camera_strings
    }

    /// Last laid-out native [`CameraLayout`] when Camera Mode is open.
    pub fn camera_layout(&self) -> Option<&CameraLayout> {
        self.camera_layout.as_ref()
    }

    /// Screen rectangle of a specific native `cWinCamera` button when Camera Mode is open.
    pub fn camera_button_rect(&self, button: CameraButton) -> Option<Rect> {
        self.camera_layout
            .as_ref()
            .and_then(|layout| layout.button(button))
            .map(|placement| placement.rect)
    }

    /// Whether the bottom native Camera subpanel (`cWinCamera`) is currently open.
    pub fn camera_strip_open(&self) -> bool {
        self.camera_strip_open
    }

    /// Toggles the bottom native Camera subpanel open or closed, returning the new state.
    pub fn toggle_camera_strip(&mut self, size: [i32; 2]) -> bool {
        self.camera_strip_open = !self.camera_strip_open;
        if self.camera_strip_open {
            self.layout_camera_strip(size);
            if self.camera_strip_open {
                // Native `0x4d1734..0x4d1746` / `0x53a543`: opening Camera Mode
                // expands the control panel strip so `BackPatch.bmp` (`2036`)
                // fills the curved cluster wedge next to the Camera/Options
                // buttons. Only expand once layout accepts the viewport size.
                self.controls.expanded = true;
                self.dismiss_help();
            }
        } else {
            self.clear_camera_strip_layout();
        }
        self.camera_strip_open
    }

    /// Closes the bottom Camera subpanel if open. Returns `true` if it was open.
    pub fn close_camera_strip(&mut self) -> bool {
        if !self.camera_strip_open {
            return false;
        }
        self.camera_strip_open = false;
        self.clear_camera_strip_layout();
        true
    }

    fn clear_camera_strip_layout(&mut self) {
        self.camera_panel.clear_pointer();
        self.camera_layout = None;
        self.camera_strip_rect = None;
    }

    /// Bounding rectangle of the Camera subpanel inside the bottom panel strip
    /// area, when open.
    pub fn camera_strip_rect(&self) -> Option<Rect> {
        self.camera_strip_rect
    }

    /// Screen rectangle of the native `CamViewAlbum` (`1105`) button, when the
    /// Camera subpanel is open and Photo Album is enabled.
    pub fn album_button_rect(&self) -> Option<Rect> {
        if !self.album_button_enabled {
            return None;
        }
        self.camera_button_rect(CameraButton::ViewAlbum)
    }

    /// Releases a held native `cWinCamera` button, returning
    /// `(changed, Option<CameraCommand>)`.
    ///
    /// Size and quality toggles update `self.camera_state` in place while
    /// keeping the Camera subpanel open; `OpenPhotoAlbum` closes the
    /// subpanel before returning. Photos are taken by clicking the lot.
    pub fn release_camera_strip(
        &mut self,
        point: Option<[i32; 2]>,
    ) -> (bool, Option<CameraCommand>) {
        if self.camera_panel.pressed().is_none() {
            return (false, None);
        }
        let Some([x, y]) = point else {
            self.camera_panel.clear_pointer();
            return (true, None);
        };
        let Some(strip) = self.camera_strip_rect else {
            self.camera_panel.clear_pointer();
            return (true, None);
        };
        // Keep Quick Tips hover balloons active in `draw()`/`hover()`, while
        // allowing clicks on size/quality controls to apply the chosen setting
        // even when `Options.iff` enables `play.quick_tips` by default.
        let mut release_state = self.camera_state();
        release_state.quick_tips = false;
        let cmd =
            self.camera_panel
                .release(x, y, strip, &release_state, &self.camera_strings, &self.art);
        match cmd {
            Some(CameraCommand::SetSize(size)) => {
                self.camera_state.size = size;
                self.play(CLICK);
                (true, Some(CameraCommand::SetSize(size)))
            }
            Some(CameraCommand::SetQuality(quality)) => {
                self.camera_state.quality = quality;
                self.play(CLICK);
                (true, Some(CameraCommand::SetQuality(quality)))
            }
            Some(CameraCommand::OpenPhotoAlbum) => {
                self.play(CLICK);
                self.close_camera_strip();
                (true, Some(CameraCommand::OpenPhotoAlbum))
            }
            Some(CameraCommand::Help(topic)) => {
                self.play(WHOOSH);
                (true, Some(CameraCommand::Help(topic)))
            }
            None => (true, None),
        }
    }

    /// Computes the native Complete Collection Camera subpanel (`cWinCamera`)
    /// layout strictly inside the bottom panel strip area (`x >= hud::CLUSTER[0]`),
    /// guaranteeing zero overlap with the Live Mode cluster, clock readout,
    /// speed buttons, or Camera icon.
    pub fn layout_camera_strip(&mut self, size: [i32; 2]) {
        if !self.camera_strip_open {
            self.clear_camera_strip_layout();
            return;
        }
        let avail_w = (size[0] - hud::CLUSTER[0]).max(0);
        if avail_w < 84 || size[1] < hud::STRIP {
            self.camera_strip_open = false;
            self.clear_camera_strip_layout();
            return;
        }
        let strip = CameraPanel::strip_rect([size[0].max(0) as u32, size[1].max(0) as u32]);
        let state = self.camera_state();
        let layout = CameraLayout::compute(strip, &state, &self.camera_strings, &self.art);
        // Verified directly against Sims.exe 1.91 `camera-strip.png`: native
        // `cWinCamera` displays only its 8 controls (3 sizes, 3 qualities,
        // divider, and Photo Album) — snapshots are taken by clicking the lot
        // viewport, with no synthetic button injected into the strip.
        self.camera_strip_rect = Some(strip);
        self.camera_layout = Some(layout);
    }

    pub(super) fn draw_camera_strip(&mut self, frame: &mut Frame, size: [i32; 2]) {
        let Some(strip) = self.camera_strip_rect else {
            return;
        };
        // Native `0x53a1a9..0x53a1c3`: draw `kCameraPatch` (`CameraPatch.bmp`,
        // `2035`) over the control-panel cluster at `(165, 83)` while Camera Mode
        // is active.
        let cluster_origin = [0, size[1].saturating_sub(hud::CLUSTER[1])];
        CameraPanel::draw_cluster_patch(frame, cluster_origin, &self.art);

        let state = self.camera_state();
        let layout =
            self.camera_panel
                .draw(frame, strip, &state, &self.camera_strings, &self.art, true);
        self.camera_layout = Some(layout);
    }
}
