use crate::browser::ExtensionInfo;
use crate::core::{AppCommand, AppState, SettingsAnchor};
use crate::storage::models::PermissionDecision;
use rust_glass::context::Cursor;
use rust_glass::material::Corner;
use rust_glass::prelude::*;

pub fn permission_display(perm: &str) -> (&'static str, Icon) {
    match perm {
        "microphone" => ("Use your Microphone", Icon::Mic),
        "camera" => ("Use your Camera", Icon::Camera),
        "camera-mic" => ("Use your Camera & Microphone", Icon::Camera),
        "screen" => ("Share your Screen / Window", Icon::Window),
        "geo" | "geolocation" => ("Know your Location", Icon::Location),
        "desktop-notification" => ("Send Website Notifications", Icon::Bell),
        "persistent-storage" => ("Store Persistent Data", Icon::Folder),
        "midi" | "midi-sysex" => ("Access MIDI Devices", Icon::Flash),
        "storage-access" => ("Access Embedded Cross-Site Cookies", Icon::Shield),
        "pointerLock" => ("Lock Cursor / Pointer", Icon::Flash),
        "xr" => ("Access VR / XR Headset & Sensors", Icon::Globe),
        "autoplay-media" => ("Autoplay Audio & Video", Icon::Play),
        "popup" => ("Open Pop-ups & Redirects", Icon::Window),
        "clipboardRead" => ("Read Clipboard Contents", Icon::Copy),
        _ => ("Access Device or Site Features", Icon::Shield),
    }
}

pub fn canonical_permission_key(perm: &str) -> &str {
    match perm {
        "geolocation" => "geo",
        _ => perm,
    }
}

pub const ALL_SITE_PERMISSIONS: &[(&str, &str, Icon)] = &[
    ("camera", "Use Camera", Icon::Camera),
    ("microphone", "Use Microphone", Icon::Mic),
    ("screen", "Screen Sharing", Icon::Window),
    ("geo", "Share Location", Icon::Location),
    ("desktop-notification", "Notifications", Icon::Bell),
    ("persistent-storage", "Persistent Storage", Icon::Folder),
    ("midi", "MIDI Devices", Icon::Flash),
    ("pointerLock", "Pointer Lock", Icon::Flash),
    ("storage-access", "Cross-Site Storage Access", Icon::Shield),
    ("xr", "VR / XR Devices", Icon::Globe),
    ("autoplay-media", "Autoplay Media", Icon::Play),
    ("popup", "Pop-ups & Redirects", Icon::Window),
    ("clipboardRead", "Clipboard Access", Icon::Copy),
];

pub fn render_site_privacy_popup(
    ctx: &mut Context,
    id_source: &'static str,
    anchor: Rect,
    state: &AppState,
    commands: &mut Vec<AppCommand>,
) -> bool {
    let pop_id = Id::new(id_source);
    let active_origin = state
        .active_origin()
        .unwrap_or_else(|| "This page".to_owned());
    let active_url = state.active_url().unwrap_or("");
    let active_sec = state.active_tab().and_then(|t| t.security.as_ref());
    let is_secure = state
        .active_tab()
        .map(|t| t.is_secure)
        .or_else(|| state.active_web_panel().map(|p| p.is_secure))
        .unwrap_or(false);
    let is_internal = active_url.starts_with("aether://") || active_url.starts_with("about:");
    let is_broken = active_sec.is_some_and(|s| s.is_broken);
    let is_http_insecure = !is_internal
        && (active_sec.is_some_and(|s| s.is_insecure && !s.is_https)
            || active_url.starts_with("http://"));
    let is_bookmarked = state.is_active_url_bookmarked();
    let adblock_on = state.config.privacy.adblock_enabled;

    let mut pending_for_site: Vec<_> = state
        .pending_prompts
        .iter()
        .filter(|p| p.origin == active_origin || active_origin == "This page")
        .cloned()
        .collect();
    if pending_for_site.is_empty() && !state.pending_prompts.is_empty() {
        pending_for_site = state.pending_prompts.clone();
    }

    let more_mem = Id::new((id_source, "more_open"));
    let sec_mem = Id::new((id_source, "sec_open"));
    let mut more_open: bool = ctx.get(more_mem);
    let mut sec_open: bool = ctx.get(sec_mem);

    popup_below(ctx, pop_id, anchor, Corner::Radius(9.0), 356.0, |ui| {
        ui.spacing = 8.0;

        // Top quick actions (no duplicate Reload or Appearance controls).
        ui.grid(2, 6.0, |ui, col| match col {
            0 => {
                let mut b = Button::icon_only(Icon::Bookmark)
                    .corner(Corner::Radius(9.0))
                    .small()
                    .static_press();
                if is_bookmarked {
                    b = b.prominent();
                }
                if ui
                    .add(b.width(ui.available_width()))
                    .on_hover_text(ui, "Bookmark Page")
                    .clicked
                {
                    commands.push(AppCommand::ToggleBookmarkActive);
                }
            }
            _ => {
                if ui
                    .add(
                        Button::icon_only(Icon::Link)
                            .corner(Corner::Radius(9.0))
                            .small()
                            .static_press()
                            .width(ui.available_width()),
                    )
                    .on_hover_text(ui, "Copy Current URL")
                    .clicked
                {
                    commands.push(AppCommand::CopyActiveUrl);
                    ui.ctx.set_popup(pop_id, false);
                }
            }
        });

        // Live pending Gecko permission request banners (Mic, Camera, Location, Notifications, etc.)
        if !pending_for_site.is_empty() {
            ui.separator();
            for req in &pending_for_site {
                let (perm_label, perm_icon) = permission_display(&req.permission);
                let remember_mem = Id::new(("perm-rem", req.request_id.as_str()));
                let mut remember: bool = ui.ctx.try_get::<bool>(remember_mem).unwrap_or(true);
                ui.card(|ui| {
                    ui.spacing = 6.0;
                    ui.horizontal(|ui| {
                        ui.spacing = 8.0;
                        let icon_r = ui.allocate(Vec2::splat(26.0));
                        let accent = ui.ctx.theme.accent;
                        let icon_col = accent.ensure_contrast_on(ui.surface.darkness() > 0.5);
                        {
                            let mut p = ui.painter();
                            p.fill(icon_r, Corner::Capsule, accent.alpha(0.22));
                            p.icon(icon_r.center(), 14.0, perm_icon, icon_col);
                        }
                        ui.scope(|ui| {
                            ui.spacing = 2.0;
                            ui.strong(&format!("{} tries to:", req.origin));
                            ui.caption(perm_label);
                        });
                    });
                    ui.add(Checkbox::new(&mut remember, "Remember this decision"));
                    ui.ctx.set(remember_mem, remember);
                    ui.grid(2, 6.0, |ui, col| {
                        if col == 0 {
                            if ui
                                .add(
                                    Button::new("Allow")
                                        .icon(Icon::Check)
                                        .small()
                                        .prominent()
                                        .static_press()
                                        .width(ui.available_width()),
                                )
                                .clicked
                            {
                                commands.push(AppCommand::RespondPermissionPrompt {
                                    request_id: req.request_id.clone(),
                                    allow: true,
                                    remember,
                                });
                            }
                        } else if ui
                            .add(
                                Button::new("Block")
                                    .icon(Icon::Close)
                                    .small()
                                    .static_press()
                                    .width(ui.available_width()),
                            )
                            .clicked
                        {
                            commands.push(AppCommand::RespondPermissionPrompt {
                                request_id: req.request_id.clone(),
                                allow: false,
                                remember,
                            });
                        }
                    });
                });
            }
        }

        // Extensions quick row
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("Extensions");
            ui.spacer();
            if ui
                .add(
                    Button::new("Manage")
                        .icon(Icon::Sliders)
                        .small()
                        .static_press(),
                )
                .on_hover_text(ui, "Manage Extensions (aether://extensions)")
                .clicked
            {
                ui.ctx.set_popup(pop_id, false);
                commands.push(AppCommand::OpenExtensionsPage);
            }
        });
        ui.horizontal(|ui| {
            ui.spacing = 6.0;
            if ui
                .add(
                    Button::icon_only(Icon::Plus)
                        .corner(Corner::Radius(9.0))
                        .small()
                        .static_press(),
                )
                .on_hover_text(ui, "Add Extensions (Mozilla Store)")
                .clicked
            {
                ui.ctx.set_popup(pop_id, false);
                commands.push(AppCommand::OpenExtensionsMarketplace);
            }
            let mut sorted_exts: Vec<_> = state.extensions.iter().collect();
            sorted_exts.sort_by_key(|e| !e.enabled);
            for ext in sorted_exts.into_iter().take(4) {
                let short_name: String = ext.name.chars().take(7).collect();
                let mut btn = Button::new(&short_name)
                    .id(Id::new(("site-pop-ext", ext.id.as_str())))
                    .icon(Icon::Grid)
                    .small()
                    .static_press();
                if ext.enabled {
                    btn = btn.selected(true);
                }
                if ui
                    .add(btn)
                    .on_hover_text(
                        ui,
                        if ext.enabled {
                            "Open extension"
                        } else {
                            "Enable & open extension"
                        },
                    )
                    .clicked
                {
                    ui.ctx.set_popup(pop_id, false);
                    commands.push(AppCommand::TriggerExtensionAction { id: ext.id.clone() });
                }
            }
        });

        // Site Permissions & Privacy Controls
        ui.separator();
        let all_perms_mem = Id::new((id_source, "all_perms_open"));
        let mut all_perms_open: bool = ui.ctx.get(all_perms_mem);
        ui.horizontal(|ui| {
            ui.strong("Settings & Permissions");
            ui.spacer();
            if ui
                .add(
                    Button::new(if all_perms_open { "Less" } else { "All (13)" })
                        .small()
                        .selected(all_perms_open)
                        .static_press(),
                )
                .clicked
            {
                all_perms_open = !all_perms_open;
                ui.ctx.set(all_perms_mem, all_perms_open);
            }
        });

        let shown_perms = if all_perms_open {
            ALL_SITE_PERMISSIONS
        } else {
            &ALL_SITE_PERMISSIONS[..5]
        };
        for &(perm_key, title, icon) in shown_perms {
            let current = state
                .permissions
                .iter()
                .find(|p| {
                    p.origin == active_origin
                        && canonical_permission_key(&p.permission)
                            == canonical_permission_key(perm_key)
                })
                .map(|p| p.decision)
                .unwrap_or(PermissionDecision::Prompt);
            let status_txt = match current {
                PermissionDecision::Allow => "Allowed",
                PermissionDecision::Deny => "Blocked",
                PermissionDecision::Prompt => "Ask",
            };
            let active_tint = match current {
                PermissionDecision::Allow => Some(Color::rgb(0.18, 0.72, 0.45)),
                PermissionDecision::Deny => Some(Color::rgb(0.86, 0.25, 0.34)),
                PermissionDecision::Prompt => None,
            };
            if perm_list_row(
                ui,
                (id_source, perm_key),
                icon,
                title,
                status_txt,
                active_tint,
            ) {
                let next = match current {
                    PermissionDecision::Prompt => PermissionDecision::Allow,
                    PermissionDecision::Allow => PermissionDecision::Deny,
                    PermissionDecision::Deny => PermissionDecision::Prompt,
                };
                commands.push(AppCommand::SetSitePermission {
                    origin: active_origin.clone(),
                    permission: perm_key.to_owned(),
                    decision: next,
                });
            }
        }

        if perm_list_row(
            ui,
            (id_source, "tracking"),
            Icon::Shield,
            "Tracking & Ad Protection",
            if adblock_on { "Enabled" } else { "Paused" },
            adblock_on.then_some(Color::rgb(0.26, 0.56, 0.96)),
        ) {
            commands.push(AppCommand::SetAdblockEnabled(!adblock_on));
        }

        let spoof_on = state.config.privacy.adblock_spoof_enabled;
        if perm_list_row(
            ui,
            (id_source, "adblock_spoof"),
            Icon::Shield,
            "Anti-Adblock Spoofing",
            if spoof_on { "Active" } else { "Off" },
            spoof_on.then_some(Color::rgb(0.22, 0.72, 0.45)),
        ) {
            commands.push(AppCommand::SetAdblockSpoofEnabled(!spoof_on));
        }

        ui.separator();
        ui.horizontal(|ui| {
            let (sec_label, sec_icon, sec_tint) = if is_internal {
                ("Aether Internal", Icon::Shield, None)
            } else if is_broken {
                (
                    "Untrusted Certificate",
                    Icon::Warning,
                    Some(Color::rgb(0.90, 0.24, 0.30)),
                )
            } else if is_http_insecure || !is_secure {
                (
                    "Not Secure (HTTP)",
                    Icon::Warning,
                    Some(Color::rgb(0.92, 0.52, 0.16)),
                )
            } else if let Some(sec) = active_sec
                && !sec.issuer_org.is_empty()
            {
                (
                    "Verified HTTPS",
                    Icon::Lock,
                    Some(Color::rgb(0.18, 0.72, 0.45)),
                )
            } else {
                (
                    "Secure (HTTPS)",
                    Icon::Lock,
                    Some(Color::rgb(0.18, 0.72, 0.45)),
                )
            };
            let mut sec_btn = Button::new(sec_label)
                .icon(sec_icon)
                .corner(Corner::Radius(9.0))
                .selected(sec_open)
                .small()
                .static_press();
            if let Some(t) = sec_tint {
                sec_btn = sec_btn.tinted(t);
            }
            if ui
                .add(sec_btn)
                .on_hover_text(ui, "Inspect TLS & Certificate Signer")
                .clicked
            {
                sec_open = !sec_open;
                if sec_open {
                    more_open = false;
                }
            }
            ui.spacer();
            if ui
                .add(
                    Button::icon_only(Icon::Ellipsis)
                        .corner(Corner::Radius(9.0))
                        .selected(more_open)
                        .small()
                        .static_press(),
                )
                .on_hover_text(ui, "Site Data & Extensions")
                .clicked
            {
                more_open = !more_open;
                if more_open {
                    sec_open = false;
                }
            }
        });

        if sec_open {
            ui.card(|ui| {
                ui.spacing = 4.0;
                if is_internal {
                    ui.strong("Verified Built-In Aether Page");
                    ui.caption("Rendered natively in Rust/Gecko with no remote untrusted origin.");
                } else if is_broken {
                    ui.strong("Certificate Not Trusted / Broken");
                    let err_txt = active_sec
                        .map(|s| s.error_code.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("TLS certificate failed chain or hostname validation");
                    ui.caption(err_txt);
                } else if is_http_insecure || !is_secure {
                    ui.strong("Connection Not Encrypted (HTTP)");
                    ui.caption("No TLS certificate is presented; traffic can be intercepted.");
                } else if let Some(sec) = active_sec {
                    let signer = if !sec.issuer_org.is_empty() {
                        sec.issuer_org.clone()
                    } else if !sec.issuer_cn.is_empty() {
                        sec.issuer_cn.clone()
                    } else {
                        "Trusted Certificate Authority".to_owned()
                    };
                    let subject = if !sec.subject_cn.is_empty() {
                        sec.subject_cn.clone()
                    } else {
                        active_origin.clone()
                    };
                    ui.strong(&format!("Signed by {signer}"));
                    ui.caption(&format!("Issued to: {subject}"));
                    if !sec.protocol.is_empty() || !sec.cipher.is_empty() {
                        ui.caption(&format!("{} · {}", sec.protocol, sec.cipher));
                    }
                    if !sec.valid_until.is_empty() {
                        ui.caption(&format!(
                            "Expires {} · {}",
                            sec.valid_until,
                            if sec.built_in_root {
                                "Built-in Root CA"
                            } else {
                                "Custom / Imported Root"
                            }
                        ));
                    }
                    if !sec.sha256.is_empty() {
                        let short_fp: String = sec.sha256.chars().take(23).collect();
                        ui.caption(&format!("SHA-256: {short_fp}…"));
                    }
                } else {
                    ui.strong("HTTPS Encrypted Connection");
                    ui.caption("Certificate details will populate once handshake completes.");
                }
            });
        }

        // Inline expandable drawer so clicks inside never trigger outer popup dismiss.
        if let Some((fb_origin, fb_msg)) = &state.site_data_feedback
            && (fb_origin == &active_origin || fb_origin == "all")
        {
            ui.caption(fb_msg);
        }
        if more_open {
            ui.card(|ui| {
                ui.spacing = 4.0;
                if ui
                    .add(
                        Button::new("Clear cookies and site data")
                            .icon(Icon::Trash)
                            .corner(Corner::Radius(8.0))
                            .small()
                            .static_press()
                            .width(ui.available_width()),
                    )
                    .clicked
                {
                    ui.ctx.set(more_mem, false);
                    ui.ctx.set_popup(pop_id, false);
                    commands.push(AppCommand::ClearSiteDataActive {
                        origin: active_origin.clone(),
                    });
                }
                if ui
                    .add(
                        Button::new("Manage Extensions")
                            .icon(Icon::Grid)
                            .corner(Corner::Radius(8.0))
                            .small()
                            .static_press()
                            .width(ui.available_width()),
                    )
                    .clicked
                {
                    ui.ctx.set(more_mem, false);
                    ui.ctx.set_popup(pop_id, false);
                    commands.push(AppCommand::OpenExtensionsPage);
                }
                if ui
                    .add(
                        Button::new("Add Extensions")
                            .icon(Icon::Plus)
                            .corner(Corner::Radius(8.0))
                            .small()
                            .static_press()
                            .width(ui.available_width()),
                    )
                    .clicked
                {
                    ui.ctx.set(more_mem, false);
                    ui.ctx.set_popup(pop_id, false);
                    commands.push(AppCommand::OpenExtensionsMarketplace);
                }
                if ui
                    .add(
                        Button::new("All Site Settings")
                            .icon(Icon::Gear)
                            .corner(Corner::Radius(8.0))
                            .small()
                            .static_press()
                            .width(ui.available_width()),
                    )
                    .clicked
                {
                    ui.ctx.set(more_mem, false);
                    ui.ctx.set_popup(pop_id, false);
                    commands.push(AppCommand::OpenSettingsAnchored {
                        anchor: SettingsAnchor::SiteSettings,
                    });
                }
            });
        }
    });

    if !ctx.popup_open(pop_id) {
        more_open = false;
        sec_open = false;
    }
    ctx.set(more_mem, more_open);
    ctx.set(sec_mem, sec_open);

    popup_shown(ctx, pop_id) || ctx.popup_open(pop_id)
}

fn perm_list_row(
    ui: &mut Ui,
    id_key: (&'static str, &'static str),
    icon: Icon,
    title: &str,
    status: &str,
    tint: Option<Color>,
) -> bool {
    let w = ui.available_width();
    let row_r = ui.allocate(vec2(w, 36.0));
    let resp = ui.interact(Id::new(id_key), row_r, Sense::Click);
    if resp.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let fill = if resp.hovered {
        ui.surface.strong_fill_color()
    } else {
        Color::TRANSPARENT
    };
    let text_col = ui.surface.text_color();
    let muted = ui.surface.secondary_color();
    let icon_bg = tint.unwrap_or(ui.surface.strong_fill_color());
    let icon_fg = if tint.is_some() {
        icon_bg.contrast_ink()
    } else {
        text_col
    };

    let tw = (w - 46.0).max(40.0);
    let t_l = ui.layout_text(
        title,
        &TextStyle::new(12.5).weight(Weight::Medium).truncate(tw),
    );
    let s_l = ui.layout_text(status, &TextStyle::new(10.5).truncate(tw));
    {
        let mut p = ui.painter();
        p.fill(row_r, Corner::Radius(10.0), fill);
        let badge = Rect::from_center_size(
            vec2(row_r.min.x + 17.0, row_r.center().y),
            Vec2::splat(26.0),
        );
        p.fill(badge, Corner::Capsule, icon_bg);
        p.icon(badge.center(), 13.5, icon, icon_fg);
        p.text(vec2(row_r.min.x + 38.0, row_r.min.y + 4.0), &t_l, text_col);
        p.text(vec2(row_r.min.x + 38.0, row_r.min.y + 19.0), &s_l, muted);
    }
    resp.clicked
}

pub fn render_extensions_action_rows(
    ui: &mut Ui,
    pop_id: Id,
    extensions: &[ExtensionInfo],
    pinned_extensions: &[String],
    commands: &mut Vec<AppCommand>,
) {
    let action_exts: Vec<&ExtensionInfo> = extensions
        .iter()
        .filter(|e| e.addon_type != "theme")
        .collect();
    if action_exts.is_empty() {
        ui.caption("No user extensions installed yet. Browse AMO Store or load .xpi / unpacked extensions.");
        return;
    }
    for ext in action_exts {
        let is_pinned = pinned_extensions.contains(&ext.id);
        let mut en = ext.enabled;
        let row_w = ui.available_width().max(260.0);
        let icon_btn_w = ui.ctx.theme.control_height * 0.8;
        let tgl_w = 60.0 * 0.84;
        let gap = 6.0;
        let row_h = icon_btn_w.max(28.0);
        let row_r = ui.allocate(vec2(row_w, row_h));
        let right_w = icon_btn_w * 2.0 + tgl_w + gap * 2.0;
        let btn_w = (row_r.width() - right_w - gap).max(100.0);

        let btn_r = Rect::from_min_size(
            vec2(row_r.min.x, row_r.min.y + (row_h - icon_btn_w) * 0.5),
            vec2(btn_w, icon_btn_w),
        );
        let pin_r = Rect::from_min_size(
            vec2(
                row_r.max.x - right_w,
                row_r.min.y + (row_h - icon_btn_w) * 0.5,
            ),
            vec2(icon_btn_w, icon_btn_w),
        );
        let trash_r = Rect::from_min_size(
            vec2(pin_r.max.x + gap, row_r.min.y + (row_h - icon_btn_w) * 0.5),
            vec2(icon_btn_w, icon_btn_w),
        );
        let tgl_r = Rect::from_min_size(vec2(row_r.max.x - tgl_w, row_r.min.y), vec2(tgl_w, row_h));

        ui.in_rect(
            Id::new(("ext-row-btn-wrap", ext.id.as_str())),
            btn_r,
            |ui| {
                let trigger_resp = ui.add(
                    Button::new(&ext.name)
                        .id(Id::new(("ext-row-action", ext.id.as_str())))
                        .icon(Icon::Grid)
                        .small()
                        .selected(ext.enabled)
                        .static_press()
                        .width(btn_r.width()),
                );
                if trigger_resp.on_hover_text(ui, "Open").clicked {
                    ui.ctx.set_popup(pop_id, false);
                    commands.push(AppCommand::TriggerExtensionAction { id: ext.id.clone() });
                }
            },
        );
        ui.in_rect(
            Id::new(("ext-row-pin-wrap", ext.id.as_str())),
            pin_r,
            |ui| {
                if ui
                    .add(
                        Button::icon_only(Icon::Pin)
                            .id(Id::new(("ext-row-pin", ext.id.as_str())))
                            .small()
                            .selected(is_pinned)
                            .static_press(),
                    )
                    .on_hover_text(ui, if is_pinned { "Unpin" } else { "Pin to sidebar" })
                    .clicked
                {
                    commands.push(AppCommand::ToggleExtensionPinned { id: ext.id.clone() });
                }
            },
        );
        ui.in_rect(
            Id::new(("ext-row-trash-wrap", ext.id.as_str())),
            trash_r,
            |ui| {
                if ui
                    .add(
                        Button::icon_only(Icon::Trash)
                            .id(Id::new(("ext-row-del", ext.id.as_str())))
                            .small()
                            .static_press(),
                    )
                    .on_hover_text(ui, "Uninstall extension")
                    .clicked
                {
                    commands.push(AppCommand::UninstallExtension { id: ext.id.clone() });
                }
            },
        );
        ui.in_rect(
            Id::new(("ext-row-tgl-wrap", ext.id.as_str())),
            tgl_r,
            |ui| {
                if ui
                    .add(
                        Toggle::new(&mut en)
                            .id(Id::new(("ext-row-toggle", ext.id.as_str())))
                            .scale(0.84),
                    )
                    .changed()
                {
                    commands.push(AppCommand::SetExtensionEnabled {
                        id: ext.id.clone(),
                        enabled: en,
                    });
                }
            },
        );
    }
}

/// Renders a floating top-center Liquid Glass permission prompt notification when any site requests access.
pub fn render_pending_permission_banner(
    ctx: &mut Context,
    viewport_rect: Rect,
    state: &AppState,
    commands: &mut Vec<AppCommand>,
) -> Option<Rect> {
    let req = state.pending_prompts.first()?;
    let (perm_label, perm_icon) = permission_display(&req.permission);
    let banner_w = 380.0f32.min((viewport_rect.width() - 28.0).max(260.0));
    let banner_h = 128.0;
    let banner_r = Rect::from_min_size(
        vec2(
            viewport_rect.center().x - banner_w * 0.5,
            viewport_rect.min.y + 10.0,
        ),
        vec2(banner_w, banner_h),
    );
    let remember_mem = Id::new(("perm-rem-banner", req.request_id.as_str()));
    let mut remember: bool = ctx.try_get::<bool>(remember_mem).unwrap_or(true);

    Panel::new("aether-live-perm-banner", banner_r)
        .corner(Corner::Radius(16.0))
        .padding(12.0)
        .order(Order::Popup)
        .show(ctx, |ui| {
            ui.spacing = 6.0;
            ui.horizontal(|ui| {
                ui.spacing = 8.0;
                let icon_r = ui.allocate(Vec2::splat(28.0));
                let accent = ui
                    .ctx
                    .theme
                    .accent
                    .ensure_contrast_on(ui.surface.darkness() > 0.5);
                {
                    let mut p = ui.painter();
                    p.fill(icon_r, Corner::Capsule, accent.alpha(0.20));
                    p.icon(icon_r.center(), 15.0, perm_icon, accent);
                }
                ui.scope(|ui| {
                    ui.spacing = 2.0;
                    ui.strong(&format!("{} requests permission", req.origin));
                    ui.caption(perm_label);
                });
            });
            ui.add(Checkbox::new(&mut remember, "Remember this decision"));
            ui.ctx.set(remember_mem, remember);
            ui.grid(2, 8.0, |ui, col| match col {
                0 => {
                    if ui
                        .add(
                            Button::new("Allow")
                                .icon(Icon::Check)
                                .small()
                                .prominent()
                                .static_press()
                                .width(ui.available_width()),
                        )
                        .clicked
                    {
                        commands.push(AppCommand::RespondPermissionPrompt {
                            request_id: req.request_id.clone(),
                            allow: true,
                            remember,
                        });
                    }
                }
                _ => {
                    if ui
                        .add(
                            Button::new("Block")
                                .icon(Icon::Close)
                                .small()
                                .static_press()
                                .width(ui.available_width()),
                        )
                        .clicked
                    {
                        commands.push(AppCommand::RespondPermissionPrompt {
                            request_id: req.request_id.clone(),
                            allow: false,
                            remember,
                        });
                    }
                }
            });
        });

    Some(banner_r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::navigation::render_extensions_menu_popup;
    use rust_glass::accessibility::Role;
    use rust_glass::input::Event;

    fn run_ext_menu_frame(
        ctx: &mut Context,
        anchor: Rect,
        exts: &[ExtensionInfo],
        t: f64,
        events: &[Event],
    ) -> Vec<AppCommand> {
        let mut cmds = Vec::new();
        ctx.begin_frame(vec2(800.0, 600.0), 1.0, t, events);
        let _ = render_extensions_menu_popup(ctx, "test-ext-ham-pop", anchor, exts, &[], &mut cmds);
        ctx.end_frame();
        cmds
    }

    #[test]
    fn extensions_menu_toggle_aligns_right_and_action_triggers() -> anyhow::Result<()> {
        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        let anchor = Rect::from_min_size(vec2(380.0, 12.0), vec2(32.0, 28.0));
        let exts = vec![ExtensionInfo {
            id: "vdh@example.org".to_owned(),
            name: "Video DownloadHelper".to_owned(),
            version: "9.0.0".to_owned(),
            description: String::new(),
            enabled: true,
            addon_type: "extension".to_owned(),
            temporarily_installed: false,
            has_popup: true,
            options_url: String::new(),
            homepage_url: String::new(),
            permissions: Vec::new(),
        }];
        let pop_id = Id::new("test-ext-ham-pop");
        ctx.set_popup(pop_id, true);

        let mut t = 0.1;
        for _ in 0..8 {
            let _ = run_ext_menu_frame(&mut ctx, anchor, &exts, t, &[]);
            t += 0.05;
        }

        let nodes = ctx.access_nodes();
        let Some(manage_r) = nodes
            .iter()
            .find(|n| n.label.contains("Manage Extensions"))
            .map(|n| n.rect)
        else {
            anyhow::bail!("Manage Extensions button rendered");
        };
        let Some(amo_r) = nodes
            .iter()
            .find(|n| n.label == "AMO Store")
            .map(|n| n.rect)
        else {
            anyhow::bail!("AMO Store button rendered");
        };
        let Some(tgl_r) = nodes
            .iter()
            .find(|n| matches!(n.role, Role::Switch))
            .map(|n| n.rect)
        else {
            anyhow::bail!("Extension toggle rendered");
        };
        let Some(act_r) = nodes
            .iter()
            .find(|n| n.label.contains("Video DownloadHelper"))
            .map(|n| n.rect)
        else {
            anyhow::bail!("Extension trigger button rendered");
        };
        assert!(
            (tgl_r.max.x - manage_r.max.x).abs() <= 1.5,
            "Toggle right edge ({}) should align flush with row right edge ({}, AMO Store={})",
            tgl_r.max.x,
            manage_r.max.x,
            amo_r.max.x
        );

        let click = |ctx: &mut Context, t: &mut f64, pos: Vec2| -> Vec<AppCommand> {
            let _ = run_ext_menu_frame(
                ctx,
                anchor,
                &exts,
                *t,
                &[Event::PointerMoved(pos), Event::PointerDown],
            );
            *t += 0.016;
            let out = run_ext_menu_frame(ctx, anchor, &exts, *t, &[Event::PointerUp]);
            *t += 0.016;
            out
        };

        let clicked_cmds = click(&mut ctx, &mut t, act_r.center());
        assert!(
            clicked_cmds
                .iter()
                .any(|c| matches!(c, AppCommand::TriggerExtensionAction { id } if id == "vdh@example.org")),
            "Expected TriggerExtensionAction on click, got {clicked_cmds:?}"
        );

        ctx.set_popup(pop_id, true);
        for _ in 0..8 {
            let _ = run_ext_menu_frame(&mut ctx, anchor, &exts, t, &[]);
            t += 0.05;
        }
        let Some(tgl_r2) = ctx
            .access_nodes()
            .iter()
            .find(|n| matches!(n.role, Role::Switch))
            .map(|n| n.rect)
        else {
            anyhow::bail!("Toggle rect after reopen");
        };
        let tgl_cmds = click(&mut ctx, &mut t, tgl_r2.center());
        assert!(
            tgl_cmds.iter().any(|c| matches!(
                c,
                AppCommand::SetExtensionEnabled { id, enabled: false } if id == "vdh@example.org"
            )),
            "Expected SetExtensionEnabled(false), got {tgl_cmds:?}"
        );
        Ok(())
    }

    #[test]
    fn floating_permission_banner_renders_and_allows_prompt() -> anyhow::Result<()> {
        let db = crate::storage::Database::open_in_memory()?;
        let prof = crate::browser::BrowserProfile::from_root(
            "default",
            &std::env::temp_dir().join("aether-perm-banner-test"),
        );
        let mut state = crate::core::lifecycle::bootstrap_state(&db, prof)?;
        state
            .pending_prompts
            .push(crate::core::state::PendingPermissionPrompt {
                request_id: "perm-99".to_owned(),
                origin: "https://meet.example.com".to_owned(),
                permission: "persistent-storage".to_owned(),
            });

        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        let vp = Rect::from_min_size(vec2(100.0, 80.0), vec2(1000.0, 700.0));
        let mut t = 0.1;
        for _ in 0..4 {
            let mut cmds = Vec::new();
            ctx.begin_frame(vec2(1280.0, 900.0), 1.0, t, &[]);
            let banner = render_pending_permission_banner(&mut ctx, vp, &state, &mut cmds);
            ctx.end_frame();
            assert!(banner.is_some());
            t += 0.05;
        }
        let Some(allow_r) = ctx
            .access_nodes()
            .iter()
            .find(|n| n.label == "Allow")
            .map(|n| n.rect)
        else {
            anyhow::bail!("Allow button in permission banner");
        };
        let mut dummy = Vec::new();
        ctx.begin_frame(
            vec2(1280.0, 900.0),
            1.0,
            t,
            &[Event::PointerMoved(allow_r.center()), Event::PointerDown],
        );
        let _ = render_pending_permission_banner(&mut ctx, vp, &state, &mut dummy);
        ctx.end_frame();
        t += 0.016;
        let mut out_cmds = Vec::new();
        ctx.begin_frame(vec2(1280.0, 900.0), 1.0, t, &[Event::PointerUp]);
        let _ = render_pending_permission_banner(&mut ctx, vp, &state, &mut out_cmds);
        ctx.end_frame();
        assert!(
            out_cmds.iter().any(|c| matches!(
                c,
                AppCommand::RespondPermissionPrompt {
                    request_id,
                    allow: true,
                    remember: true
                } if request_id == "perm-99"
            )),
            "Expected Allow+Remember command, got {out_cmds:?}"
        );
        Ok(())
    }

    #[test]
    fn site_privacy_popup_shows_both_disabled_and_enabled_extensions() -> anyhow::Result<()> {
        let db = crate::storage::Database::open_in_memory()?;
        let prof = crate::browser::BrowserProfile::from_root(
            "default",
            &std::env::temp_dir().join("aether-site-pop-ext-test"),
        );
        let mut state = crate::core::lifecycle::bootstrap_state(&db, prof)?;
        state.extensions = vec![crate::browser::ExtensionInfo {
            id: "{b9db16a4-6edc-47ec-a1f4-b86292ed211d}".to_owned(),
            name: "Video DownloadHelper".to_owned(),
            version: "9.5.0.2".to_owned(),
            description: String::new(),
            enabled: false,
            addon_type: "extension".to_owned(),
            temporarily_installed: false,
            has_popup: true,
            options_url: String::new(),
            homepage_url: String::new(),
            permissions: Vec::new(),
        }];
        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        let pop_id = Id::new("test-site-pop-ext");
        ctx.set_popup(pop_id, true);
        let anchor = Rect::from_min_size(vec2(120.0, 40.0), vec2(220.0, 32.0));
        let mut cmds = Vec::new();
        ctx.begin_frame(vec2(1280.0, 900.0), 1.0, 0.1, &[]);
        let _ = render_site_privacy_popup(&mut ctx, "test-site-pop-ext", anchor, &state, &mut cmds);
        ctx.end_frame();
        let nodes = ctx.access_nodes();
        assert!(
            nodes.iter().any(|n| n.label.contains("Video D")),
            "Disabled installed extension must still appear in site popup Extensions row"
        );
        assert!(
            nodes.iter().any(|n| n.label == "Manage"),
            "Site popup Extensions row must include Manage button"
        );
        Ok(())
    }
}
