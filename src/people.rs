//! Other people on Noctorium: finding them by username, following them, and friends -- two people who follow each other.
//! The words are Noctorium-Base's `People.kt`.

use serde::Deserialize;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub username: String,
    pub name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub following: bool,
    #[serde(default)]
    pub follows_you: bool,
    #[serde(default)]
    pub friends: bool,
    /// From a profile that was opened: whether the rest may be seen, and the rest.
    #[serde(default)]
    pub visible: Option<bool>,
    #[serde(default)]
    pub followers: Option<i64>,
    #[serde(default)]
    pub followed: Option<i64>,
    /// What they play now; none when nothing, or where it may not be seen.
    #[serde(default)]
    pub now_playing: Option<Playing>,
    /// Their last plays, newest first; none where they may not be seen or are not shared.
    #[serde(default)]
    pub recent_plays: Option<Vec<Playing>>,
}

/// A song somebody plays or played, as their player said it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playing {
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub artwork_url: Option<String>,
}

impl Person {
    /// Under their name.
    pub fn line(&self) -> String {
        let relation = match () {
            _ if self.friends => " · Friends",
            _ if self.follows_you => " · Follows you",
            _ if self.private => " · Private",
            _ => "",
        };
        format!("@{}{relation}", self.username)
    }

    pub fn follow_label(&self) -> &'static str {
        match (self.following, self.follows_you) {
            (true, _) => "Following",
            (_, true) => "Follow back",
            _ => "Follow",
        }
    }

    /// What an opened profile says under the name.
    pub fn about(&self) -> String {
        match (self.visible, self.followers) {
            (Some(false), _) => "This account is private. Follow each other to be friends and see the rest.".into(),
            (_, Some(n)) => format!("{n} follower{} · follows {}", if n == 1 { "" } else { "s" }, self.followed.unwrap_or(0)),
            _ => String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum List {
    #[default]
    Friends,
    Followers,
    Following,
}

impl List {
    pub const ALL: [List; 3] = [List::Friends, List::Followers, List::Following];

    pub fn label(self) -> &'static str {
        match self {
            List::Friends => "Friends",
            List::Followers => "Followers",
            List::Following => "Following",
        }
    }
}

/// What the People part of the account page shows.
#[derive(Clone, Debug, Default)]
pub struct People {
    /// What was searched for; empty shows `list`.
    pub query: String,
    pub list: List,
    pub found: Vec<Person>,
    pub opened: Option<Person>,
    pub loading: bool,
    pub asked: bool,
    pub error: Option<String>,
    /// Which asking is the latest, so that an older one's answer is let go.
    pub id: u64,
}

impl People {
    /// A letter is not a search.
    pub fn searching(&self) -> bool {
        self.query.trim().trim_start_matches('@').chars().count() >= 2
    }

    pub fn path(&self) -> String {
        if self.searching() {
            format!("/api/people?q={}", crate::ytdlp::percent_encode(self.query.trim()))
        } else {
            format!("/api/people?list={}", self.list.label().to_lowercase())
        }
    }

    pub fn nobody(&self) -> &'static str {
        match (self.searching(), self.list) {
            (true, _) => "Nobody by that name.",
            (_, List::Friends) => "No friends yet. Follow somebody; when they follow you back, they are here.",
            _ => "Nobody yet.",
        }
    }

    /// Somebody as they now are, wherever they are shown.
    pub fn replace(&mut self, now: Person) {
        for shown in self.found.iter_mut().chain(self.opened.as_mut()) {
            if shown.username == now.username {
                *shown = now.clone();
            }
        }
    }
}

pub fn list(token: &str, path: &str) -> Result<Vec<Person>, String> {
    let answer = crate::account::get(token, path)?;
    serde_json::from_value(answer["people"].clone()).map_err(|_| "The service replied with something unexpected.".into())
}

/// One person; with `action` (`follow`, `unfollow`, `remove`), after it.
pub fn person(token: &str, username: &str, action: Option<&str>) -> Result<Person, String> {
    let path = format!("/api/people/{}", crate::ytdlp::percent_encode(username));
    let answer = match action {
        Some(action) => crate::account::post(token, &path, serde_json::json!({ "action": action }))?,
        None => crate::account::get(token, &path)?,
    };
    serde_json::from_value(answer["person"].clone()).map_err(|_| "The service replied with something unexpected.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bo(more: serde_json::Value) -> Person {
        let mut said = serde_json::json!({ "username": "bo", "name": "Bo", "avatarUrl": null, "private": true, "following": false, "followsYou": true, "friends": false });
        said.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(said).unwrap()
    }

    #[test]
    fn people_are_put_in_words() {
        let person = bo(serde_json::json!({}));
        assert_eq!((person.line().as_str(), person.follow_label(), person.about().as_str()), ("@bo · Follows you", "Follow back", ""));
        let friend = bo(serde_json::json!({ "following": true, "friends": true, "visible": true, "followers": 1, "followed": 3 }));
        assert_eq!((friend.line().as_str(), friend.follow_label(), friend.about().as_str()), ("@bo · Friends", "Following", "1 follower · follows 3"));
        assert!(bo(serde_json::json!({ "visible": false, "followers": null })).about().contains("private"));
        assert_eq!(bo(serde_json::json!({ "followsYou": false })).line(), "@bo · Private");
    }

    #[test]
    fn a_search_or_a_list_is_asked_for() {
        let mut people = People { query: " @b".into(), list: List::Followers, ..Default::default() };
        assert_eq!(people.path(), "/api/people?list=followers");
        people.query = "bo & co".into();
        assert!(people.path().starts_with("/api/people?q=bo+%26+co"), "{}", people.path());
        people.found = vec![bo(serde_json::json!({}))];
        people.opened = people.found.first().cloned();
        people.replace(bo(serde_json::json!({ "friends": true })));
        assert!(people.found[0].friends && people.opened.as_ref().unwrap().friends);
    }
}
