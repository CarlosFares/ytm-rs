//! Fork: audio profiles on the `App` (the rules and the file are in
//! `crate::fork::profiles`). A profile is put on the sound the moment its song starts
//! sounding (`start_current`, a gapless advance), through the same fields the player bar's
//! cards edit, so the engine's own glide applies. The listener's own values wait in
//! `Active::globals`; `App::save` writes those (`hide` / `show`).

use egui::{Align2, Color32, Rect, Sense, Ui, vec2};

use super::{App, widgets};
use crate::audio::reverb::RoomSize;
use crate::audio::stereo::Crossfeed;
use crate::fork::profiles::{Change, Snapshot, Source};
use crate::theme::{self, icon};

/// Room the badge takes in the bar's right-hand buttons.
const BADGE_STEP: f32 = 64.0;

impl App {
    fn fork_profile_live(&self) -> Snapshot {
        Snapshot {
            eq_on: self.eq_on,
            eq_gains: self.eq_gains,
            crossfeed: self.stereo.crossfeed.key().to_owned(),
            mono: self.stereo.mono,
            balance: self.stereo.balance,
            tempo_on: self.tempo_on,
            speed: self.speed,
            keep_pitch: self.keep_pitch,
            transpose: self.transpose,
            reverb: self.reverb,
            reverb_room: self.reverb_room.key().to_owned(),
        }
    }

    /// Sets the fields only. `keep_tempo`: a profile that changes the tempo needs the
    /// speed button on, and never turns it off.
    fn fork_profile_fields(&mut self, s: &Snapshot, keep_tempo: bool) {
        self.eq_on = s.eq_on;
        self.eq_gains = s.eq_gains;
        self.stereo.crossfeed = Crossfeed::from_key(&s.crossfeed);
        self.stereo.mono = s.mono;
        self.stereo.balance = s.balance;
        self.tempo_on = if keep_tempo { self.tempo_on || s.tempo_on || s.tempo_changed() } else { s.tempo_on };
        self.speed = s.speed;
        self.keep_pitch = s.keep_pitch;
        self.transpose = s.transpose;
        self.reverb = s.reverb;
        self.reverb_room = RoomSize::from_key(&s.reverb_room);
    }

    /// The playlist the song playing came from (not one that joined the queue after it).
    fn fork_list_id(&self) -> Option<&str> {
        match &self.queue_source {
            Some(crate::model::Target::Playlist(id)) if !self.queue.plays_elsewhere() => Some(id),
            _ => None,
        }
    }

    fn fork_profile_apply(&mut self, change: Option<Change>) {
        let Some(change) = change else { return };
        match change {
            Change::Apply(p) => self.fork_profile_fields(&p, true),
            Change::Restore(g) => self.fork_profile_fields(&g, false),
        }
        // To the engine, which glides there.
        self.set_eq();
        self.audio.set_stereo(self.stereo);
        self.sync_tempo();
    }

    /// The song sounding is (or may be) a new one: its profile, else the listener's own.
    pub(super) fn fork_profile_switch(&mut self) {
        if !self.fork.settings.profiles {
            return;
        }
        self.fork.profiles.begin(self.backend.data_dir());
        let track = self.current_id().map(str::to_owned);
        let list = self.fork_list_id().map(str::to_owned);
        let live = self.fork_profile_live();
        let change = self.fork.profiles.switch(track.as_deref(), list.as_deref(), self.jam.active(), &live);
        self.fork_profile_apply(change);
    }

    /// Every frame, cheap: the file arriving, a jam starting or ending, the queue ending.
    pub(super) fn fork_profile_tick(&mut self) {
        if !self.fork.settings.profiles {
            self.fork.profiles.switched_off();
            // Switched off while a profile sounds: the listener's own settings come back.
            if let Some(g) = self.fork.profiles.release() {
                self.fork_profile_apply(Some(Change::Restore(g)));
            }
            return;
        }
        let jam = self.jam.active();
        let arrived = self.fork.profiles.poll();
        // Switched back on: the song playing gets its profile.
        let on = self.fork.profiles.switched_on();
        if arrived || on || self.fork.profiles.jam_changed(jam) {
            self.fork_profile_switch();
        } else if self.fork.profiles.active.is_some() && (self.ended || self.current().is_none()) {
            let g = self.fork.profiles.release();
            self.fork_profile_apply(g.map(Change::Restore));
        }
    }

    /// For `save`: the listener's own settings stand in the fields while it writes them.
    /// Give what this returns to `fork_profile_show` afterwards.
    pub(super) fn fork_profile_hide(&mut self) -> Option<Snapshot> {
        let g = self.fork.profiles.active.as_ref()?.globals.clone();
        let live = self.fork_profile_live();
        self.fork_profile_fields(&g, false);
        Some(live)
    }

    pub(super) fn fork_profile_show(&mut self, live: Option<Snapshot>) {
        if let Some(l) = live {
            self.fork_profile_fields(&l, false);
        }
    }

    fn fork_profile_shown(&self) -> bool {
        self.fork.settings.profiles && self.current().is_some() && !self.jam.active() && (self.fork.profiles.active.is_some() || self.tempo_on || self.eq_on)
    }
}

/// Room for the badge among the bar's right-hand buttons.
pub(super) fn bar_width(app: &App) -> f32 {
    if app.fork_profile_shown() { BADGE_STEP } else { 0.0 }
}

/// The badge: which profile is sounding, and a menu to keep the settings as one. Dim, with
/// no profile sounding, while the speed or equalizer is on: how a first one is made.
pub(super) fn badge(app: &mut App, ui: &mut Ui, at: egui::Pos2, accent: Color32) {
    if !app.fork_profile_shown() {
        return;
    }
    let source = app.fork.profiles.active.as_ref().map(|a| a.source);
    let (label, tip) = match source {
        Some(Source::Track) => (tr!("fork-profile-track"), tr!("fork-profile-track-tip")),
        Some(Source::Playlist) => (tr!("fork-profile-playlist"), tr!("fork-profile-playlist-tip")),
        None => (tr!("fork-profile-none"), tr!("fork-profile-none-tip")),
    };
    let pill = Rect::from_center_size(at, vec2(BADGE_STEP - 10.0, 22.0));
    let resp = widgets::named(ui.interact(pill, ui.scope_id().with("fork-profile"), Sense::click()), tip).on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.15);
    let lit = source.is_some();
    let fill = if lit { theme::with_alpha(accent, 0.20 + 0.10 * h) } else { theme::glass(0.05 + 0.07 * h) };
    ui.painter().rect_filled(pill, pill.height() / 2.0, fill);
    widgets::focus_ring(ui, &resp, pill, pill.height() / 2.0);
    let color = if lit { accent } else { theme::lerp_color(theme::text_dim(), theme::text(), h) };
    ui.painter().text(pill.center(), Align2::CENTER_CENTER, label, theme::semibold(11.5), color);

    let (mut save_track, mut save_list, mut reset) = (false, false, false);
    let has_list = app.fork_list_id().is_some();
    let popup = widgets::menu_popup(&resp).align(egui::RectAlign::TOP_END).align_alternatives(&[egui::RectAlign::BOTTOM_END]);
    popup.show(|ui| {
        widgets::menu_body(ui, 230.0);
        save_track = widgets::menu_action(ui, None, tr!("fork-profile-save-track"));
        ui.add_enabled_ui(has_list, |ui| {
            save_list = widgets::menu_action(ui, None, tr!("fork-profile-save-playlist"));
        });
        widgets::menu_divider(ui);
        ui.add_enabled_ui(source.is_some(), |ui| {
            reset = widgets::menu_action(ui, Some(icon::HISTORY), tr!("fork-profile-reset"));
        });
    });
    if save_track || save_list || reset {
        let track = app.current_id().map(str::to_owned);
        let list = app.fork_list_id().map(str::to_owned);
        let live = app.fork_profile_live();
        let (t, l) = (track.as_deref(), list.as_deref());
        let msg = if reset {
            app.fork.profiles.reset(t, l).then(|| {
                app.fork_profile_switch();
                tr!("fork-profile-removed")
            })
        } else {
            let (src, id) = if save_track { (Source::Track, t) } else { (Source::Playlist, l) };
            id.map(|id| if app.fork.profiles.save(src, id, t, l, &live) { tr!("fork-profile-saved") } else { tr!("fork-profile-full") })
        };
        if let Some(m) = msg {
            app.toast(m);
        }
    }
}
