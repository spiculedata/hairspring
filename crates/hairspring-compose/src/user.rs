//! Which numbers a user has, by the rules Docker has for `user`: the accounts are those of the image.
use crate::export::Text;

/// The largest number Docker takes.
const MAX_ID: u32 = i32::MAX as u32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Who {
    pub(crate) uid: u32,
    pub(crate) gid: u32,
    /// Its own group first.
    pub(crate) groups: Vec<u32>,
    pub(crate) home: String,
}

struct Account<'a> {
    name: &'a str,
    uid: u32,
    gid: u32,
    home: &'a str,
}

fn accounts(passwd: &str) -> impl Iterator<Item = Account<'_>> {
    passwd.lines().filter_map(|line| {
        let mut fields = line.trim().split(':');
        let (name, _password) = (fields.next()?, fields.next()?);
        let (uid, gid) = (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?);
        let home = fields.nth(1).unwrap_or_default();
        Some(Account {
            name,
            uid,
            gid,
            home,
        })
    })
}

/// The name, number and members of each group.
fn groups(group: &str) -> impl Iterator<Item = (&str, u32, &str)> {
    group.lines().filter_map(|line| {
        let mut fields = line.trim().split(':');
        let (name, _password) = (fields.next()?, fields.next()?);
        Some((
            name,
            fields.next()?.parse().ok()?,
            fields.next().unwrap_or_default(),
        ))
    })
}

fn number(text: &str) -> Result<Option<u32>, String> {
    match text.parse::<i64>() {
        Err(_) => Ok(None),
        Ok(id) => match u32::try_from(id) {
            Ok(id) if id <= MAX_ID => Ok(Some(id)),
            _ => Err("its `user` has a number that Docker does not take".into()),
        },
    }
}

fn known<'a>(text: &'a Text, file: &str) -> Result<&'a str, String> {
    match text {
        Text::Here(text) => Ok(text),
        Text::Missing => Ok(""),
        Text::Other => Err(format!(
            "its image has no ordinary file {file}, so its user cannot be looked up"
        )),
    }
}

/// Who `user` is: empty, or `user` or `user:group`, each a name or a number.
pub(crate) fn who(user: &str, passwd: &Text, group: &Text) -> Result<Who, String> {
    let (passwd, group) = (known(passwd, "/etc/passwd")?, known(group, "/etc/group")?);
    let (user, wanted) = user.split_once(':').unwrap_or((user, ""));
    let uid = if user.is_empty() {
        Some(0)
    } else {
        number(user)?
    };
    let account = accounts(passwd).find(|a| match uid {
        Some(uid) => a.uid == uid,
        None => a.name == user,
    });
    let (uid, gid) = match (&account, uid) {
        (Some(account), _) => (account.uid, account.gid),
        (None, Some(uid)) => (uid, 0),
        // Not shown: it is text from the file.
        (None, None) => return Err("its `user` is not in the image's /etc/passwd".into()),
    };
    let home = account.as_ref().map_or("", |a| a.home);
    let is_member = |members: &str| {
        let name = account.as_ref().map(|a| a.name);
        members.split(',').any(|member| Some(member) == name)
    };
    let (gid, more) = if wanted.is_empty() {
        let of_user = groups(group).filter(|(_, _, members)| is_member(members));
        (gid, of_user.map(|(_, gid, _)| gid).collect())
    } else {
        let named = |(name, gid, _)| (name == wanted).then_some(gid);
        let gid = match number(wanted)? {
            Some(gid) => gid,
            None => groups(group)
                .find_map(named)
                .ok_or("the group in its `user` is not in the image's /etc/group")?,
        };
        (gid, Vec::new())
    };
    let mut all = vec![gid];
    for gid in more {
        if !all.contains(&gid) {
            all.push(gid);
        }
    }
    Ok(Who {
        uid,
        gid,
        groups: all,
        home: if home.is_empty() { "/" } else { home }.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWD: &str = "root:x:0:0:root:/root:/bin/sh\nodd line\npostgres:x:70:71:Pg:/var/lib/postgresql:/bin/sh\n1000:x:5:6::/five:\nnohome:x:8:8\n";
    const GROUP: &str =
        "root:x:0:root\nbin:x:1:root,bin\nwheel:x:10:root\npostgres:x:71:\nssl:x:101:postgres\n";

    fn ask(user: &str) -> Result<(u32, u32, Vec<u32>, String), String> {
        let text = |t: &str| Text::Here(t.into());
        let who = who(user, &text(PASSWD), &text(GROUP))?;
        Ok((who.uid, who.gid, who.groups, who.home))
    }

    #[test]
    fn users_are_looked_up_as_docker_does() {
        let is =
            |uid, gid, groups: &[u32], home: &str| Ok((uid, gid, groups.to_vec(), home.into()));
        assert_eq!(ask(""), is(0, 0, &[0, 1, 10], "/root"));
        assert_eq!(ask("0"), is(0, 0, &[0, 1, 10], "/root"));
        assert_eq!(
            ask("postgres"),
            is(70, 71, &[71, 101], "/var/lib/postgresql")
        );
        assert_eq!(ask("70"), is(70, 71, &[71, 101], "/var/lib/postgresql"));
        assert_eq!(
            ask("postgres:ssl"),
            is(70, 101, &[101], "/var/lib/postgresql")
        );
        assert_eq!(ask("postgres:5"), is(70, 5, &[5], "/var/lib/postgresql"));
        assert_eq!(
            ask("1000"),
            is(1000, 0, &[0], "/"),
            "a number is never a name"
        );
        assert_eq!(ask("1000:1000"), is(1000, 1000, &[1000], "/"));
        assert_eq!(ask("nohome"), is(8, 8, &[8], "/"));
        assert_eq!(ask(":wheel"), is(0, 10, &[10], "/root"));
    }

    #[test]
    fn a_user_that_is_not_there_is_an_error_that_does_not_show_it() {
        for bad in ["hunter2", "postgres:hunter2", "-1", "4294967295", "0:-1"] {
            let said = ask(bad).unwrap_err();
            assert!(!said.contains("hunter2"), "{said}");
        }
    }

    #[test]
    fn an_image_without_accounts_has_numbers_only() {
        let who = |user| who(user, &Text::Missing, &Text::Missing);
        assert_eq!(who("").unwrap().groups, [0]);
        assert_eq!(who("65532:65532").unwrap().uid, 65532);
        assert!(who("app").is_err());
        assert!(super::who("0", &Text::Other, &Text::Missing).is_err());
    }
}
