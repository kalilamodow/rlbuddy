use crate::{
    matches::apis::{
        AvatarAPI, EpicIdAPI, NameAPI, PlayerSkillInformation, PlaylistSkillInformation, RankAPI,
    },
    player_info::PlayerInfoServiceCommand,
    rocket_league::{Platform, Playlist, Team},
    stats_api::{MatchState, MatchUpdate, PlayerData, PlayerStats, TeamScores},
};
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::SystemTime};

#[derive(Debug, Clone)]
pub struct MatchPlayer {
    pub name: String,
    pub platform: Platform,
    pub player_id: String,
    pub team: Team,
    pub stats: PlayerStats,
    pub left: bool,
    pub uncensored_name: Option<Arc<String>>,
    pub epic_name: Option<Arc<String>>,
    pub skill: Option<Arc<PlayerSkillInformation>>,
    pub avatar_url: Option<Arc<String>>,
    pub is_local_player: bool,
}

impl MatchPlayer {
    fn from_data(value: PlayerData, local_player_id: Option<&String>) -> Self {
        Self {
            name: value.name,
            platform: value.platform,
            is_local_player: Some(&value.platform_id) == local_player_id,
            player_id: value.platform_id,
            team: value.team,
            stats: value.stats,
            left: false,
            uncensored_name: None,
            epic_name: None,
            skill: None,
            avatar_url: None,
        }
    }

    fn update_data(&mut self, value: PlayerData) {
        self.name = value.name;
        self.platform = value.platform;
        self.player_id = value.platform_id;
        self.team = value.team;
        self.stats = value.stats;
    }

    pub fn display_name_is_censored(&self) -> bool {
        self.display_name().chars().all(|c| c == '*')
    }

    pub fn uncensor_with(&mut self, api: &NameAPI) {
        self.uncensored_name = api.get(&self.player_id);
    }

    pub fn display_name(&self) -> &str {
        // unwrap or else gives a error idk why
        match &self.uncensored_name {
            Some(name) => name,
            None => self.name.as_str(),
        }
    }

    pub fn open_player_info_command(&self) -> Option<PlayerInfoServiceCommand> {
        open_player_info_command(
            self.epic_name.as_ref().map(AsRef::as_ref),
            self.platform,
            self.display_name(),
            &self.player_id,
        )
    }
}

#[derive(Debug, Clone)]
pub struct MatchOverInfo {
    pub timestamp: SystemTime,
    pub winner: Option<Team>,
}

#[derive(Debug, Clone)]
pub struct MatchInfo {
    pub players: Vec<MatchPlayer>,
    pub score: TeamScores,
    pub our_team: Team,
    pub finish: Option<MatchOverInfo>,
    pub started_at: SystemTime,
    pub max_active_players: usize,
    pub arena: &'static str,
    pub playlist: Playlist,
    pub state: MatchState,
}

impl MatchInfo {
    pub fn new(mut update: MatchUpdate, local_player_id: Option<&String>) -> Self {
        normalize_bot_player_ids(&mut update.players);
        Self {
            score: update.score,
            our_team: our_team(&update.players, local_player_id),
            finish: None,
            started_at: SystemTime::now(),
            max_active_players: update.players.len(),
            arena: update.arena,
            playlist: update.playlist,
            state: update.state,
            players: update
                .players
                .into_iter()
                .map(|p| MatchPlayer::from_data(p, local_player_id))
                .collect(),
        }
    }

    pub fn update(
        &mut self,
        mut updated: MatchUpdate,
        local_player_id: Option<&String>,
        rank_api: &RankAPI,
        epic_id_api: &EpicIdAPI,
        name_api: &NameAPI,
        avatar_api: &AvatarAPI,
    ) {
        self.state = updated.state;
        self.max_active_players = self.max_active_players.max(updated.players.len());
        self.score = updated.score;

        normalize_bot_player_ids(&mut updated.players);
        for player in &mut self.players {
            let updated_pos = updated
                .players
                .iter()
                .position(|p| p.platform_id == player.player_id);
            if let Some(updated_pos) = updated_pos {
                let updated_player = updated.players.swap_remove(updated_pos);
                player.update_data(updated_player);
                player.left = false;
            } else {
                player.left = true;
            }
        }

        for remaining_player in updated.players {
            self.players
                .push(MatchPlayer::from_data(remaining_player, local_player_id));
        }

        self.update_ranks(rank_api);
        self.update_epic_ids(epic_id_api);
        self.uncensor_names(name_api);
        self.load_avatar_urls(avatar_api);

        self.our_team = self
            .players
            .iter()
            .find(|p| p.is_local_player)
            .map_or(Team::Blue, |p| p.team);
        self.players.sort_by_key(|p| p.team != self.our_team);
    }

    fn on_each_player<F: Fn(&mut MatchPlayer), C: Fn(&MatchPlayer) -> bool>(
        &mut self,
        func: F,
        check: C,
    ) {
        for player in &mut self.players {
            if check(player) {
                func(player);
            }
        }
    }

    pub fn update_ranks(&mut self, api: &RankAPI) {
        self.on_each_player(
            |p| p.skill = api.get(&p.player_id),
            |c| c.platform != Platform::Bot,
        );
    }

    pub fn update_epic_ids(&mut self, api: &EpicIdAPI) {
        self.on_each_player(
            |p| p.epic_name = api.get(&p.player_id),
            |c| matches!(c.platform, Platform::Switch),
        );
    }

    pub fn uncensor_names(&mut self, api: &NameAPI) {
        self.on_each_player(
            |p| p.uncensor_with(api),
            // there are name changers on epic now so we might need to uncensor that
            |p| p.display_name_is_censored() || matches!(p.platform, Platform::Epic),
        );
    }

    pub fn load_avatar_urls(&mut self, api: &AvatarAPI) {
        for player in &mut self.players {
            //                to &MatchPlayer
            if let Ok(key) = (&*player).try_into() {
                player.avatar_url = api.get(&key);
            }
        }
    }

    pub fn is_win(&self) -> bool {
        self.finish.as_ref().and_then(|f| f.winner) == Some(self.our_team)
    }
}

fn normalize_bot_player_ids(players: &mut [PlayerData]) {
    // bots all share the same id so replace it for comparisons
    for player_or_bot_hmm in players {
        if player_or_bot_hmm.platform == Platform::Bot {
            player_or_bot_hmm.platform_id = player_or_bot_hmm.name.clone();
        }
    }
}

fn our_team(players: &[PlayerData], local_player_id: Option<&String>) -> Team {
    players
        .iter()
        .find(|p| Some(&p.platform_id) == local_player_id)
        .map_or(Team::Blue, |p| p.team)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum StrippedPlayerType {
    LocalPlayer(PlayerStats),
    RemotePlayer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrippedPlayer {
    pub name: String,
    pub player_id: String,
    pub epic_id: Option<String>,
    pub rank_in_mode: Option<PlaylistSkillInformation>,
    pub player_type: StrippedPlayerType,
    pub team: Team,
    pub platform: Platform,
    pub avatar_url: Option<String>,
}

impl StrippedPlayer {
    fn from_player(value: MatchPlayer, playlist: Playlist) -> Self {
        Self {
            name: value.display_name().to_owned(),
            player_id: value.player_id,
            player_type: if value.is_local_player {
                StrippedPlayerType::LocalPlayer(value.stats)
            } else {
                StrippedPlayerType::RemotePlayer
            },
            rank_in_mode: value.skill.and_then(|s| {
                s.get_playlist(playlist.in_ranked().unwrap_or(playlist))
                    .cloned()
            }),
            team: value.team,
            platform: value.platform,
            epic_id: value.epic_name.as_ref().map(|s| s.as_ref().clone()),
            avatar_url: value.avatar_url.as_ref().map(|s| s.as_ref().clone()),
        }
    }

    pub fn is_local_player(&self) -> bool {
        matches!(self.player_type, StrippedPlayerType::LocalPlayer(_))
    }

    pub fn open_player_info_command(&self) -> Option<PlayerInfoServiceCommand> {
        open_player_info_command(
            self.epic_id.as_ref(),
            self.platform,
            &self.name,
            &self.player_id,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrippedMatchInfo {
    pub start_time: SystemTime,
    pub end_time: SystemTime,
    pub winner: Team,
    pub score: TeamScores,
    pub playlist: Playlist,
    pub players: Vec<StrippedPlayer>,
}

impl StrippedMatchInfo {
    pub fn our_team(&self) -> Team {
        self.players
            .iter()
            .find(|p| p.is_local_player())
            .map_or(Team::Blue, |p| p.team)
    }
}

impl From<MatchInfo> for StrippedMatchInfo {
    fn from(value: MatchInfo) -> Self {
        Self {
            start_time: value.started_at,
            end_time: value
                .finish
                .as_ref()
                .map_or_else(SystemTime::now, |f| f.timestamp),
            winner: value.finish.and_then(|f| f.winner).unwrap_or(Team::Blue),
            score: value.score,
            playlist: value.playlist,
            players: value
                .players
                .into_iter()
                .map(|p| StrippedPlayer::from_player(p, value.playlist))
                .collect(),
        }
    }
}

fn open_player_info_command(
    epic_name: Option<&String>,
    platform: Platform,
    display_name: &str,
    player_id: &str,
) -> Option<PlayerInfoServiceCommand> {
    if let Some(epic_name) = epic_name {
        return Some(PlayerInfoServiceCommand::Open(
            Platform::Epic,
            epic_name.clone(),
        ));
    }

    let (platform, id) = match platform {
        Platform::Bot => return None,
        Platform::Steam => (Platform::Steam, player_id.split('|').nth(1).unwrap()),
        _ => (platform, display_name),
    };

    Some(PlayerInfoServiceCommand::Open(platform, id.to_owned()))
}
