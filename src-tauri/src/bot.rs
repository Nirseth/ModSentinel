// Discord moderation bot: slash commands, anti-spam and a log channel.

use crate::config::{self, t};
use crate::Log;
use regex::Regex;
use serde_json::{Map, Value};
use serenity::all::*;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

pub struct Settings {
    token: String,
    guild: GuildId,
    log_channel: Option<ChannelId>,
    max_messages: usize,
    interval: Duration,
    timeout_minutes: i64,
    max_mentions: usize,
    block_invites: bool,
    banned_words: Vec<String>,
}

impl Settings {
    pub fn from_config(c: &Map<String, Value>) -> Result<Self, String> {
        let num = |k: &str, d: u64| config::get(c, k).parse::<u64>().unwrap_or(d);
        let guild = config::get(c, "GUILD_ID").parse::<u64>().ok().filter(|&id| id > 0)
            .ok_or_else(|| t("El ID del servidor debe ser solo números.", "The server ID must be numbers only."))?;
        Ok(Settings {
            token: config::get(c, "DISCORD_TOKEN").into(),
            guild: GuildId::new(guild),
            log_channel: config::get(c, "LOG_CHANNEL_ID").parse::<u64>().ok().filter(|&id| id > 0).map(ChannelId::new),
            max_messages: num("SPAM_MAX_MESSAGES", 5) as usize,
            interval: Duration::from_secs(num("SPAM_INTERVAL_SECONDS", 5)),
            timeout_minutes: num("SPAM_TIMEOUT_MINUTES", 10) as i64,
            max_mentions: num("MAX_MENTIONS", 5) as usize,
            block_invites: config::get(c, "BLOCK_INVITES") != "false",
            banned_words: config::get(c, "BANNED_WORDS").split(',').map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect(),
        })
    }
}

struct Handler {
    s: Settings,
    log: Log,
    // userId -> recent messages (channel, message, lowercase text, when)
    recent: Mutex<HashMap<UserId, Vec<(ChannelId, MessageId, String, Instant)>>>,
}

/// Runs until the connection ends (bad token, missing intent...) or the task is aborted.
pub async fn run(s: Settings, log: Log) {
    let intents = GatewayIntents::GUILDS | GatewayIntents::GUILD_MESSAGES | GatewayIntents::MESSAGE_CONTENT; // MESSAGE_CONTENT: needed by the anti-spam
    let token = s.token.clone();
    let handler = Handler { s, log: log.clone(), recent: Mutex::new(HashMap::new()) };
    let mut client = match Client::builder(&token, intents).event_handler(handler).await {
        Ok(c) => c,
        Err(e) => return log(t(&format!("❌ No pude conectar: {e}"), &format!("❌ Could not connect: {e}"))),
    };
    if let Err(e) = client.start().await {
        log(match e {
            Error::Gateway(GatewayError::InvalidAuthentication) => t("❌ El token del bot no es válido. Cópialo de nuevo desde el Developer Portal (Bot → Reset Token).", "❌ The bot token is not valid. Copy it again from the Developer Portal (Bot → Reset Token)."),
            Error::Gateway(GatewayError::DisallowedGatewayIntents) => t("❌ Falta activar \"Message Content Intent\" en el Developer Portal (pestaña Bot → Privileged Gateway Intents).", "❌ Turn on \"Message Content Intent\" in the Developer Portal (Bot tab → Privileged Gateway Intents)."),
            e => t(&format!("❌ No pude conectar: {e}"), &format!("❌ Could not connect: {e}")),
        });
    }
}

// ---------- Command definitions (/command) ----------
// default_member_permissions: only members with that permission see and can use the command.

fn localized_es(text: &str) -> [(&'static str, String); 2] {
    [("es-ES", text.to_string()), ("es-419", text.to_string())] // shown to users whose Discord is in Spanish
}
fn cmd(name: &str, en: &str, es: &str, perm: Option<Permissions>) -> CreateCommand {
    let mut c = CreateCommand::new(name).description(en);
    for (loc, text) in localized_es(es) {
        c = c.description_localized(loc, text);
    }
    if let Some(p) = perm {
        c = c.default_member_permissions(p);
    }
    c
}
fn opt(kind: CommandOptionType, name: &str, en: &str, es: &str) -> CreateCommandOption {
    let mut o = CreateCommandOption::new(kind, name, en);
    for (loc, text) in localized_es(es) {
        o = o.description_localized(loc, text);
    }
    o
}
fn user_opt() -> CreateCommandOption {
    opt(CommandOptionType::User, "user", "The member", "El miembro").required(true)
}
fn role_opt() -> CreateCommandOption {
    opt(CommandOptionType::Role, "role", "The role", "El rol").required(true)
}
fn reason_opt() -> CreateCommandOption {
    opt(CommandOptionType::String, "reason", "Reason (optional)", "Razón (opcional)")
}

fn commands() -> Vec<CreateCommand> {
    use CommandOptionType as O;
    let p = |x| Some(x);
    vec![
        cmd("ban", "Ban a user from the server", "Banea a un usuario del servidor", p(Permissions::BAN_MEMBERS))
            .add_option(user_opt())
            .add_option(reason_opt())
            .add_option(opt(O::Integer, "delete_days", "Delete their messages from the last N days (0-7)", "Borrar sus mensajes de los últimos N días (0-7)").min_int_value(0).max_int_value(7)),
        cmd("unban", "Unban a user", "Quita el ban a un usuario", p(Permissions::BAN_MEMBERS))
            .add_option(opt(O::String, "id", "ID of the banned user", "ID del usuario baneado").required(true))
            .add_option(reason_opt()),
        cmd("kick", "Kick a user from the server", "Expulsa a un usuario del servidor", p(Permissions::KICK_MEMBERS))
            .add_option(user_opt())
            .add_option(reason_opt()),
        cmd("timeout", "Time out a user for a while", "Silencia a un usuario por un tiempo", p(Permissions::MODERATE_MEMBERS))
            .add_option(user_opt())
            .add_option(opt(O::Integer, "minutes", "Duration in minutes (max. 40320 = 28 days)", "Duración en minutos (máx. 40320 = 28 días)").required(true).min_int_value(1).max_int_value(40320))
            .add_option(reason_opt()),
        cmd("untimeout", "Remove a user's timeout", "Quita el silencio a un usuario", p(Permissions::MODERATE_MEMBERS))
            .add_option(user_opt()),
        cmd("warn", "Warn a user (sent by direct message)", "Advierte a un usuario (le llega por mensaje privado)", p(Permissions::MODERATE_MEMBERS))
            .add_option(user_opt())
            .add_option(opt(O::String, "reason", "Reason", "Motivo").required(true)),
        cmd("clear", "Delete messages in this channel", "Borra mensajes de este canal", p(Permissions::MANAGE_MESSAGES))
            .add_option(opt(O::Integer, "amount", "How many messages (1-100)", "Cuántos mensajes (1-100)").required(true).min_int_value(1).max_int_value(100))
            .add_option(opt(O::User, "user", "Only this user's messages", "Solo los mensajes de este usuario")),
        cmd("role", "Manage roles", "Gestiona roles", p(Permissions::MANAGE_ROLES))
            .add_option(opt(O::SubCommand, "add", "Give a role to a user", "Da un rol a un usuario").add_sub_option(user_opt()).add_sub_option(role_opt()))
            .add_option(opt(O::SubCommand, "remove", "Take a role from a user", "Quita un rol a un usuario").add_sub_option(user_opt()).add_sub_option(role_opt()))
            .add_option(opt(O::SubCommand, "create", "Create a new role", "Crea un rol nuevo")
                .add_sub_option(opt(O::String, "name", "Role name", "Nombre del rol").required(true))
                .add_sub_option(opt(O::String, "color", "Hex color, e.g. #ff8800", "Color hex, ej: #ff8800"))
                .add_sub_option(opt(O::Boolean, "hoist", "Show it separately in the member list", "Mostrarlo separado en la lista de miembros"))
                .add_sub_option(opt(O::Boolean, "mentionable", "Let anyone mention it", "Que cualquiera pueda mencionarlo")))
            .add_option(opt(O::SubCommand, "delete", "Delete a role", "Elimina un rol").add_sub_option(role_opt())),
        cmd("lock", "Lock this channel (nobody can write)", "Bloquea este canal (nadie puede escribir)", p(Permissions::MANAGE_CHANNELS)),
        cmd("unlock", "Unlock this channel", "Desbloquea este canal", p(Permissions::MANAGE_CHANNELS)),
        cmd("slowmode", "Turn on slow mode in this channel", "Activa el modo lento en este canal", p(Permissions::MANAGE_CHANNELS))
            .add_option(opt(O::Integer, "seconds", "Seconds between messages (0 = off)", "Segundos entre mensajes (0 = desactivar)").required(true).min_int_value(0).max_int_value(21600)),
        cmd("userinfo", "Show information about a user", "Muestra información de un usuario", None)
            .add_option(opt(O::User, "user", "The member (empty = you)", "El miembro (vacío = tú)")),
        cmd("serverinfo", "Show information about the server", "Muestra información del servidor", None),
    ]
}

// ---------- Options of one command ----------

#[derive(Default)]
struct Opts {
    user: Option<(User, Option<Vec<RoleId>>)>, // the user and, if they are in the server, their roles
    role: Option<Role>,
    strings: HashMap<String, String>,
    ints: HashMap<String, i64>,
    bools: HashMap<String, bool>,
    sub: Option<String>,
}

fn read_opts(list: Vec<ResolvedOption>, o: &mut Opts) {
    for opt in list {
        match opt.value {
            ResolvedValue::User(u, m) => o.user = Some((u.clone(), m.map(|m| m.roles.clone()))),
            ResolvedValue::Role(r) => o.role = Some(r.clone()),
            ResolvedValue::String(s) => _ = o.strings.insert(opt.name.into(), s.into()),
            ResolvedValue::Integer(i) => _ = o.ints.insert(opt.name.into(), i),
            ResolvedValue::Boolean(b) => _ = o.bools.insert(opt.name.into(), b),
            ResolvedValue::SubCommand(inner) => {
                o.sub = Some(opt.name.into());
                read_opts(inner, o);
            }
            _ => {}
        }
    }
}

// ---------- Role hierarchy checks ----------

/// Highest role position of a list of roles (0 = only @everyone).
fn top(guild: &Guild, roles: &[RoleId]) -> u16 {
    roles.iter().filter_map(|r| guild.roles.get(r)).map(|r| r.position).max().unwrap_or(0)
}

struct Ctx<'a> {
    ctx: &'a Context,
    cmd: &'a CommandInteraction,
    guild_id: GuildId,
    o: Opts,
}

fn bot_too_low() -> String {
    t("Mi rol está por debajo del de ese usuario/rol. Sube el rol del bot en Ajustes del servidor > Roles.", "My role is below that user/role. Move the bot's role up in Server Settings > Roles.")
}
fn not_in_server() -> String {
    t("Ese usuario no está en el servidor.", "That user is not in the server.")
}

impl Ctx<'_> {
    fn reason(&self) -> String {
        self.o.strings.get("reason").cloned().unwrap_or_else(|| t("Sin razón", "No reason"))
    }
    fn audit(&self) -> String {
        format!("{} — {} {}", self.reason(), t("por", "by"), self.cmd.user.tag()).chars().take(500).collect()
    }
    fn user(&self) -> Result<&User, String> {
        self.o.user.as_ref().map(|(u, _)| u).ok_or_else(not_in_server)
    }
    /// (owner, my top role, bot's top role, a role list's top) from the cache.
    fn positions(&self, target: &[RoleId]) -> Result<(UserId, u16, u16, u16), String> {
        let guild = self.guild_id.to_guild_cached(&self.ctx.cache).ok_or_else(|| t("El servidor aún no cargó, prueba de nuevo.", "The server is still loading, try again."))?;
        let mine = self.cmd.member.as_ref().map(|m| top(&guild, &m.roles)).unwrap_or(0);
        let me = self.ctx.cache.current_user().id;
        let bot = guild.members.get(&me).map(|m| top(&guild, &m.roles)).unwrap_or(0);
        Ok((guild.owner_id, mine, bot, top(&guild, target)))
    }
    /// Same rules as before: not yourself, not the owner, not someone with your role or higher; the bot must be above them.
    fn check_target(&self) -> Result<UserId, String> {
        let (user, roles) = self.o.user.as_ref().ok_or_else(not_in_server)?;
        let roles = roles.as_ref().ok_or_else(not_in_server)?;
        let (owner, mine, bot, theirs) = self.positions(roles)?;
        if user.id == self.cmd.user.id {
            return Err(t("No puedes usar esto contigo mismo.", "You can't use this on yourself."));
        }
        if user.id == owner {
            return Err(t("No puedes actuar sobre el dueño del servidor.", "You can't act on the server owner."));
        }
        if self.cmd.user.id != owner && theirs >= mine {
            return Err(t("Ese usuario tiene un rol igual o superior al tuyo.", "That user has a role equal to or higher than yours."));
        }
        if bot <= theirs {
            return Err(bot_too_low());
        }
        Ok(user.id)
    }
    fn check_role(&self, role: &Role) -> Result<(), String> {
        if role.id.get() == self.guild_id.get() {
            return Err(t("No se puede usar @everyone.", "@everyone can't be used."));
        }
        if role.managed {
            return Err(t("Ese rol lo maneja una integración/bot, no se puede tocar.", "That role is managed by an integration/bot and can't be changed."));
        }
        let (owner, mine, bot, _) = self.positions(&[])?;
        if bot <= role.position {
            return Err(bot_too_low());
        }
        if self.cmd.user.id != owner && role.position >= mine {
            return Err(t("Ese rol es igual o superior a tu rol más alto.", "That role is equal to or higher than your highest role."));
        }
        Ok(())
    }
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ---------- Command logic ----------
// Each returns the confirmation text (it is replied and logged automatically),
// or None if it already replied by itself.

async fn run_command(c: &Ctx<'_>, h: &Handler) -> Result<Option<String>, String> {
    let http = &c.ctx.http;
    let g = c.guild_id;
    let channel = c.cmd.channel_id;
    let reason = c.reason();
    Ok(Some(match c.cmd.data.name.as_str() {
        "ban" => {
            let user = c.user()?.clone();
            if c.o.user.as_ref().is_some_and(|(_, roles)| roles.is_some()) {
                c.check_target()?;
            }
            let days = c.o.ints.get("delete_days").copied().unwrap_or(0).clamp(0, 7) as u8;
            g.ban_with_reason(http, user.id, days, c.audit()).await.map_err(err)?;
            t(&format!("🔨 **{}** fue baneado.\nRazón: {reason}", user.tag()), &format!("🔨 **{}** was banned.\nReason: {reason}", user.tag()))
        }
        "unban" => {
            let id = c.o.strings.get("id").map(|s| s.trim()).unwrap_or_default();
            let not_found = || t("No encontré un ban con esa ID.", "No ban found with that ID.");
            let id = UserId::new(id.parse::<u64>().ok().filter(|&n| n > 0).ok_or_else(not_found)?);
            g.unban(http, id).await.map_err(|_| not_found())?;
            let name = id.to_user(c.ctx).await.map(|u| u.tag()).unwrap_or_else(|_| id.to_string());
            t(&format!("✅ **{name}** fue desbaneado."), &format!("✅ **{name}** was unbanned."))
        }
        "kick" => {
            let id = c.check_target()?;
            g.kick_with_reason(http, id, &c.audit()).await.map_err(err)?;
            let tag = c.user()?.tag();
            t(&format!("👢 **{tag}** fue expulsado.\nRazón: {reason}"), &format!("👢 **{tag}** was kicked.\nReason: {reason}"))
        }
        "timeout" => {
            let id = c.check_target()?;
            let minutes = c.o.ints.get("minutes").copied().unwrap_or(1);
            let until = Timestamp::from_unix_timestamp(Timestamp::now().unix_timestamp() + minutes * 60).map_err(err)?;
            g.edit_member(http, id, EditMember::new().disable_communication_until_datetime(until).audit_log_reason(&c.audit())).await.map_err(err)?;
            t(&format!("🔇 <@{id}> silenciado por **{minutes} min**.\nRazón: {reason}"), &format!("🔇 <@{id}> timed out for **{minutes} min**.\nReason: {reason}"))
        }
        "untimeout" => {
            let id = c.check_target()?;
            g.edit_member(http, id, EditMember::new().enable_communication().audit_log_reason(&c.audit())).await.map_err(err)?;
            t(&format!("🔊 <@{id}> ya puede hablar de nuevo."), &format!("🔊 <@{id}> can talk again."))
        }
        "warn" => {
            let id = c.check_target()?;
            let gname = g.name(&c.ctx.cache).unwrap_or_default();
            let dm = t(&format!("⚠️ Recibiste una advertencia en **{gname}**.\nMotivo: {reason}"), &format!("⚠️ You received a warning in **{gname}**.\nReason: {reason}"));
            let sent = c.user()?.direct_message(http, CreateMessage::new().content(dm)).await.is_ok();
            t(&format!("⚠️ <@{id}> fue advertido.\nRazón: {reason}"), &format!("⚠️ <@{id}> was warned.\nReason: {reason}"))
                + &if sent { String::new() } else { t("\n*(no pude mandarle DM, los tiene cerrados)*", "\n*(could not DM them, their DMs are closed)*") }
        }
        "clear" => {
            c.cmd.defer_ephemeral(http).await.map_err(err)?;
            let amount = c.o.ints.get("amount").copied().unwrap_or(1).clamp(1, 100) as usize;
            let from = c.o.user.as_ref().map(|(u, _)| u.id);
            let messages = channel.messages(http, GetMessages::new().limit(100)).await.map_err(err)?;
            // Discord only bulk-deletes messages under 14 days old: older ones are skipped.
            let limit = Timestamp::now().unix_timestamp() - 14 * 86400 + 60;
            let ids: Vec<MessageId> = messages.iter()
                .filter(|m| from.is_none_or(|u| m.author.id == u) && m.timestamp.unix_timestamp() > limit)
                .take(amount).map(|m| m.id).collect();
            match ids.len() {
                0 => {}
                1 => channel.delete_message(http, ids[0]).await.map_err(err)?,
                _ => channel.delete_messages(http, &ids).await.map_err(err)?,
            }
            let n = ids.len();
            c.cmd.edit_response(http, EditInteractionResponse::new().content(t(&format!("🧹 Borré {n} mensajes."), &format!("🧹 Deleted {n} messages.")))).await.map_err(err)?;
            let by = c.cmd.user.id;
            let of = from.map(|u| format!(" ({} <@{u}>)", t("de", "from"))).unwrap_or_default();
            h.log_to_channel(c.ctx, t(&format!("🧹 <@{by}> borró {n} mensajes en <#{channel}>{of}"), &format!("🧹 <@{by}> deleted {n} messages in <#{channel}>{of}"))).await;
            return Ok(None);
        }
        "role" => {
            let by = format!("{} {}", t("Por", "By"), c.cmd.user.tag());
            match c.o.sub.as_deref() {
                Some("create") => {
                    let hex = c.o.strings.get("color").map(|s| s.trim_start_matches('#').to_string());
                    let color = match hex {
                        Some(h) if h.len() == 6 => Some(u32::from_str_radix(&h, 16).map_err(|_| t("Color inválido. Usa formato #ff8800", "Invalid color. Use the format #ff8800"))?),
                        Some(_) => return Err(t("Color inválido. Usa formato #ff8800", "Invalid color. Use the format #ff8800")),
                        None => None,
                    };
                    let mut edit = EditRole::new()
                        .name(c.o.strings.get("name").cloned().unwrap_or_default())
                        .hoist(c.o.bools.get("hoist").copied().unwrap_or(false))
                        .mentionable(c.o.bools.get("mentionable").copied().unwrap_or(false))
                        .audit_log_reason(&by);
                    if let Some(col) = color {
                        edit = edit.colour(col);
                    }
                    let role = g.create_role(http, edit).await.map_err(err)?;
                    t(&format!("✨ Rol <@&{}> creado.", role.id), &format!("✨ Role <@&{}> created.", role.id))
                }
                sub => {
                    let role = c.o.role.clone().ok_or("role")?;
                    c.check_role(&role)?;
                    if sub == Some("delete") {
                        g.delete_role(http, role.id).await.map_err(err)?;
                        return Ok(Some(t(&format!("🗑️ Rol **{}** eliminado.", role.name), &format!("🗑️ Role **{}** deleted.", role.name))));
                    }
                    let (user, roles) = c.o.user.as_ref().ok_or_else(not_in_server)?;
                    roles.as_ref().ok_or_else(not_in_server)?;
                    if sub == Some("add") {
                        http.add_member_role(g, user.id, role.id, Some(&by)).await.map_err(err)?;
                        t(&format!("➕ <@{}> ahora tiene el rol <@&{}>.", user.id, role.id), &format!("➕ <@{}> now has the <@&{}> role.", user.id, role.id))
                    } else {
                        http.remove_member_role(g, user.id, role.id, Some(&by)).await.map_err(err)?;
                        t(&format!("➖ Le quité el rol <@&{}> a <@{}>.", role.id, user.id), &format!("➖ Removed the <@&{}> role from <@{}>.", role.id, user.id))
                    }
                }
            }
        }
        name @ ("lock" | "unlock") => {
            let lock = name == "lock";
            let everyone = RoleId::new(g.get());
            // Keep whatever else @everyone already has in this channel; only "Send messages" changes.
            let current = c.ctx.cache.guild(g).and_then(|gd| gd.channels.get(&channel).map(|ch| ch.permission_overwrites.clone()))
                .ok_or_else(|| t("Este tipo de canal no se puede bloquear.", "This type of channel can't be locked."))?
                .into_iter().find(|o| o.kind == PermissionOverwriteType::Role(everyone));
            let (allow, mut deny) = current.map(|o| (o.allow, o.deny)).unwrap_or_default();
            deny.set(Permissions::SEND_MESSAGES, lock);
            let allow = allow - Permissions::SEND_MESSAGES;
            channel.create_permission(http, PermissionOverwrite { allow, deny, kind: PermissionOverwriteType::Role(everyone) }).await.map_err(err)?;
            if lock {
                t(&format!("🔒 <#{channel}> bloqueado."), &format!("🔒 <#{channel}> locked."))
            } else {
                t(&format!("🔓 <#{channel}> desbloqueado."), &format!("🔓 <#{channel}> unlocked."))
            }
        }
        "slowmode" => {
            let secs = c.o.ints.get("seconds").copied().unwrap_or(0).clamp(0, 21600) as u16;
            channel.edit(http, EditChannel::new().rate_limit_per_user(secs)).await.map_err(err)?;
            if secs > 0 {
                t(&format!("🐢 Modo lento: {secs}s en <#{channel}>."), &format!("🐢 Slow mode: {secs}s in <#{channel}>."))
            } else {
                t(&format!("⚡ Modo lento desactivado en <#{channel}>."), &format!("⚡ Slow mode turned off in <#{channel}>."))
            }
        }
        "userinfo" => {
            let id = c.o.user.as_ref().map(|(u, _)| u.id).unwrap_or(c.cmd.user.id);
            let member = g.member(c.ctx, id).await.map_err(|_| not_in_server())?;
            let roles: Vec<String> = member.roles.iter().map(|r| format!("<@&{r}>")).collect();
            let roles = if roles.is_empty() { t("Ninguno", "None") } else { roles.join(" ").chars().take(1024).collect() };
            let ts = |s: i64| format!("<t:{s}:R>");
            let color = member.colour(&c.ctx.cache).unwrap_or(Colour::new(0x5865f2));
            let embed = CreateEmbed::new()
                .colour(color)
                .author(CreateEmbedAuthor::new(member.user.tag()).icon_url(member.face()))
                .thumbnail(member.face())
                .field("ID", member.user.id.to_string(), true)
                .field(t("Cuenta creada", "Account created"), ts(member.user.created_at().unix_timestamp()), true)
                .field(t("Entró al servidor", "Joined the server"), member.joined_at.map(|j| ts(j.unix_timestamp())).unwrap_or("?".into()), true)
                .field("Roles", roles, false);
            c.cmd.create_response(http, CreateInteractionResponse::Message(CreateInteractionResponseMessage::new().embed(embed))).await.map_err(err)?;
            return Ok(None);
        }
        "serverinfo" => {
            let embed = {
                let gd = g.to_guild_cached(&c.ctx.cache).ok_or_else(|| t("El servidor aún no cargó, prueba de nuevo.", "The server is still loading, try again."))?;
                let mut e = CreateEmbed::new()
                    .colour(0x5865f2)
                    .title(&gd.name)
                    .field(t("Miembros", "Members"), gd.member_count.to_string(), true)
                    .field(t("Canales", "Channels"), gd.channels.len().to_string(), true)
                    .field("Roles", gd.roles.len().to_string(), true)
                    .field(t("Dueño", "Owner"), format!("<@{}>", gd.owner_id), true)
                    .field(t("Creado", "Created"), format!("<t:{}:D>", g.created_at().unix_timestamp()), true);
                if let Some(icon) = gd.icon_url() {
                    e = e.thumbnail(icon);
                }
                e
            };
            c.cmd.create_response(http, CreateInteractionResponse::Message(CreateInteractionResponseMessage::new().embed(embed))).await.map_err(err)?;
            return Ok(None);
        }
        _ => return Ok(None),
    }))
}

static INVITE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(discord\.gg|discord(app)?\.com/invite)/\S+").unwrap());

impl Handler {
    /// Posts a notice in the log channel (if one is set).
    async fn log_to_channel(&self, ctx: &Context, text: String) {
        let Some(ch) = self.s.log_channel else { return };
        let embed = CreateEmbed::new().colour(0xfee75c).description(text).timestamp(Timestamp::now());
        if let Err(e) = ch.send_message(&ctx.http, CreateMessage::new().embed(embed)).await {
            (self.log)(format!("❌ Log: {e}"));
        }
    }

    /// Anti-spam. Returns (messages to delete, reason, time out?) when the message breaks a rule.
    fn spam_check(&self, msg: &Message) -> Option<(Vec<MessageId>, String, bool)> {
        let s = &self.s;
        let text = msg.content.to_lowercase();
        // 1) Invites to other servers and banned words: the message is deleted and a notice is posted.
        if s.block_invites && INVITE.is_match(&msg.content) {
            return Some((vec![msg.id], t("Invitaciones a otros servidores no permitidas", "Invites to other servers are not allowed"), false));
        }
        if s.banned_words.iter().any(|w| text.contains(w)) {
            return Some((vec![msg.id], t("Lenguaje no permitido", "Language not allowed"), false));
        }
        // 2) Too many mentions in one message: deleted and timed out.
        if msg.mentions.len() + msg.mention_roles.len() >= s.max_mentions || msg.mention_everyone {
            return Some((vec![msg.id], t("Spam de menciones", "Mention spam"), true));
        }
        // 3) Flood: many messages in a row, or the same message repeated.
        let now = Instant::now();
        let mut recent = self.recent.lock().unwrap();
        recent.retain(|_, list| list.iter().any(|m| now - m.3 < s.interval)); // so the map does not grow forever
        let list = recent.entry(msg.author.id).or_default();
        list.retain(|m| now - m.3 < s.interval);
        list.push((msg.channel_id, msg.id, text.clone(), now));
        let repeated = !text.is_empty() && list.iter().filter(|m| m.2 == text).count() >= 3;
        if list.len() >= s.max_messages || repeated {
            let ids = list.iter().map(|m| m.1).collect();
            recent.remove(&msg.author.id);
            let reason = if repeated { t("Mensajes repetidos", "Repeated messages") } else { t("Flood de mensajes", "Message flood") };
            return Some((ids, reason, true));
        }
        None
    }

    /// Moderators (anyone who can manage messages) skip the anti-spam.
    fn is_moderator(&self, ctx: &Context, msg: &Message) -> bool {
        let (Some(gid), Some(member)) = (msg.guild_id, msg.member.as_ref()) else { return false };
        let Some(guild) = ctx.cache.guild(gid) else { return false };
        if guild.owner_id == msg.author.id {
            return true;
        }
        let everyone = RoleId::new(gid.get());
        let perms = member.roles.iter().chain(std::iter::once(&everyone))
            .filter_map(|r| guild.roles.get(r))
            .fold(Permissions::empty(), |p, r| p | r.permissions);
        perms.contains(Permissions::ADMINISTRATOR) || perms.contains(Permissions::MANAGE_MESSAGES)
    }

    async fn punish(&self, ctx: &Context, msg: &Message, ids: Vec<MessageId>, reason: String, mute: bool) {
        for id in ids {
            let _ = msg.channel_id.delete_message(&ctx.http, id).await;
        }
        let mut action = t("mensaje borrado", "message deleted");
        if mute {
            let mins = self.s.timeout_minutes;
            let until = Timestamp::from_unix_timestamp(Timestamp::now().unix_timestamp() + mins * 60).ok();
            if let (Some(gid), Some(until)) = (msg.guild_id, until) {
                let audit = format!("Anti-spam: {reason}");
                let edit = EditMember::new().disable_communication_until_datetime(until).audit_log_reason(&audit);
                if gid.edit_member(&ctx.http, msg.author.id, edit).await.is_ok() {
                    action = t(&format!("silenciado {mins} min"), &format!("timed out {mins} min"));
                }
            }
        }
        let author = msg.author.id;
        let notice = msg.channel_id.say(&ctx.http, format!("🛡️ <@{author}>, {} ({action}).", reason.to_lowercase())).await;
        if let Ok(notice) = notice {
            let http = ctx.http.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(6)).await;
                let _ = notice.delete(&http).await;
            });
        }
        let ch = msg.channel_id;
        self.log_to_channel(ctx, t(&format!("🛡️ **Anti-spam** — <@{author}> en <#{ch}>\nMotivo: {reason}\nAcción: {action}"), &format!("🛡️ **Anti-spam** — <@{author}> in <#{ch}>\nReason: {reason}\nAction: {action}"))).await;
    }
}

#[serenity::async_trait]
impl EventHandler for Handler {
    async fn ready(&self, ctx: Context, ready: Ready) {
        let cmds = commands();
        let n = cmds.len();
        let name = match self.s.guild.to_partial_guild(&ctx.http).await {
            Ok(g) => g.name,
            Err(_) => return (self.log)(t("❌ No encuentro el servidor. Revisa el ID del servidor y que el bot esté invitado a él.", "❌ Server not found. Check the server ID and that the bot is invited to it.")),
        };
        if let Err(e) = self.s.guild.set_commands(&ctx.http, cmds).await {
            return (self.log)(format!("❌ {e}"));
        }
        let tag = ready.user.tag();
        (self.log)(t(&format!("✅ Conectado como {tag} — {n} comandos registrados en \"{name}\""), &format!("✅ Logged in as {tag} — {n} commands registered in \"{name}\"")));
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        let Interaction::Command(cmd) = interaction else { return };
        let Some(guild_id) = cmd.guild_id else { return };
        let mut o = Opts::default();
        read_opts(cmd.data.options(), &mut o);
        let c = Ctx { ctx: &ctx, cmd: &cmd, guild_id, o };
        match run_command(&c, self).await {
            Ok(Some(text)) => {
                let embed = CreateEmbed::new().colour(0x57f287).description(&text);
                let _ = cmd.create_response(&ctx.http, CreateInteractionResponse::Message(CreateInteractionResponseMessage::new().embed(embed))).await;
                let by = cmd.user.id;
                self.log_to_channel(&ctx, format!("{text}\n*{}: <@{by}>*", t("Moderador", "Moderator"))).await;
            }
            Ok(None) => {}
            Err(e) => {
                let text = format!("❌ {e}");
                // Already deferred (clear)? Then follow up; otherwise reply. Only the moderator sees it.
                if cmd.create_response(&ctx.http, CreateInteractionResponse::Message(CreateInteractionResponseMessage::new().content(&text).ephemeral(true))).await.is_err() {
                    let _ = cmd.create_followup(&ctx.http, CreateInteractionResponseFollowup::new().content(&text).ephemeral(true)).await;
                }
            }
        }
    }

    async fn message(&self, ctx: Context, msg: Message) {
        if msg.guild_id != Some(self.s.guild) || msg.author.bot || msg.member.is_none() || self.is_moderator(&ctx, &msg) {
            return;
        }
        if let Some((ids, reason, mute)) = self.spam_check(&msg) {
            self.punish(&ctx, &msg, ids, reason, mute).await;
        }
    }
}
