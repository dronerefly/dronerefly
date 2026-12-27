use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryInfo {
    pub id: String,
    pub name: String,
    /// Flights, those of the trash left out
    pub count: Option<u64>,
    /// Goes up at each change
    pub revision: Option<u64>,
    #[serde(default)]
    pub has: Features,
    #[serde(default)]
    pub can: Rights,
}

/// Flags that are a list of words in JSON. A word this version doesn't know is left out.
macro_rules! words {
    ($(#[$meta:meta])* $name:ident { $($(#[$doc:meta])* $word:ident,)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(from = "Vec<String>", into = "Vec<String>")]
        pub struct $name {
            $($(#[$doc])* pub $word: bool,)*
        }

        impl From<Vec<String>> for $name {
            fn from(words: Vec<String>) -> Self {
                let has = |word: &str| words.iter().any(|known| known == word);
                $name { $($word: has(stringify!($word)),)* }
            }
        }

        impl From<$name> for Vec<String> {
            fn from(flags: $name) -> Self {
                let words = [$((flags.$word, stringify!($word)),)*];
                let words = words.into_iter().filter(|(on, _)| *on);
                words.map(|(_, word)| word.to_owned()).collect()
            }
        }
    };
}

words! {
    /// What a library offers
    Features {
        names,
        notes,
        tags,
        colors,
        /// Of the flights whose log tells none
        dates,
        equipment,
        /// Who added each flight
        people,
        maintenance,
        trash,
        details,
        search,
        stats,
        map,
    }
}

words! {
    /// What the user may do in a library
    Rights {
        add,
        edit,
        /// Of the flights they added
        edit_own,
        delete,
        /// Of the flights they added
        delete_own,
        purge,
    }
}

impl Rights {
    /// Those of a library of one's own
    pub const ALL: Rights = Rights {
        add: true,
        edit: true,
        edit_own: true,
        delete: true,
        delete_own: true,
        purge: true,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_are_words_and_an_unknown_one_is_left_out() {
        let has: Features = serde_json::from_str(r#"["tags", "holograms", "map"]"#).unwrap();
        let expected = Features {
            tags: true,
            map: true,
            ..Features::default()
        };
        assert_eq!(has, expected);
        assert_eq!(serde_json::to_string(&has).unwrap(), r#"["tags","map"]"#);
    }
}
