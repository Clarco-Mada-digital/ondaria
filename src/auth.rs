//! Accès à distance par jeton. Les jetons sont stockés hachés (SHA-256) :
//! même une copie de la base ne permet pas de prendre la main sur la radio.
//! Un lien perdu ne se réaffiche donc pas : il se renouvelle (même nom, même rôle).

use crate::db::{new_id, now_str, Db};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Lecture seule : voir l'antenne et la programmation.
    Viewer,
    /// Animateur : cartwall, passer un titre, file d'attente.
    Host,
    /// Programmateur : bibliothèque, grille, émissions, pub, envoi de fichiers.
    Programmer,
    /// Administrateur : tout, y compris serveurs de diffusion et accès.
    Admin,
}

impl Role {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "viewer" => Some(Role::Viewer),
            "host" => Some(Role::Host),
            "programmer" => Some(Role::Programmer),
            "admin" => Some(Role::Admin),
            _ => None,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Host => "host",
            Role::Programmer => "programmer",
            Role::Admin => "admin",
        }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct TokenInfo {
    pub id: String,
    pub name: String,
    pub role: Role,
    pub created_at: String,
    pub last_used: Option<String>,
}

pub fn hash(token: &str) -> String {
    let d = Sha256::digest(token.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn generate() -> String {
    let mut b = [0u8; 24];
    getrandom::getrandom(&mut b).expect("aléa système");
    // alphabet sans caractères ambigus, lisible au téléphone
    const A: &[u8] = b"abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    b.iter().map(|x| A[*x as usize % A.len()] as char).collect()
}

pub fn create(db: &Db, name: &str, role: Role) -> anyhow::Result<(TokenInfo, String)> {
    let tok = generate();
    let id = new_id();
    let now = now_str();
    db.with(|c| {
        c.execute(
            "INSERT INTO tokens(id,name,role,hash,created_at) VALUES(?1,?2,?3,?4,?5)",
            params![id, name, role.as_str(), hash(&tok), now],
        )
    })?;
    Ok((TokenInfo { id, name: name.into(), role, created_at: now, last_used: None }, tok))
}

pub fn check(db: &Db, token: &str) -> Option<TokenInfo> {
    if token.len() < 16 {
        return None;
    }
    let h = hash(token);
    let r: Option<(String, String, String, String, Option<String>)> = db
        .with(|c| {
            c.query_row(
                "SELECT id,name,role,created_at,last_used FROM tokens WHERE hash=?1 AND revoked=0",
                [&h],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
        })
        .ok()
        .flatten();
    let (id, name, role, created_at, last_used) = r?;
    let now = now_str();
    // on ne réécrit la date d'utilisation qu'une fois par minute
    if last_used.as_deref().map(|l| &l[..16.min(l.len())]) != Some(&now[..16]) {
        let _ = db.with(|c| c.execute("UPDATE tokens SET last_used=?2 WHERE id=?1", params![id, now]));
    }
    Some(TokenInfo { id, name, role: Role::parse(&role)?, created_at, last_used })
}

pub fn list(db: &Db) -> Vec<TokenInfo> {
    db.with(|c| {
        let mut st = c.prepare("SELECT id,name,role,created_at,last_used FROM tokens WHERE revoked=0 ORDER BY created_at")?;
        let v = st
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get(3)?, r.get(4)?))
            })?
            .filter_map(|x| x.ok())
            .filter_map(|(id, name, role, created_at, last_used)| {
                Some(TokenInfo { id, name, role: Role::parse(&role)?, created_at, last_used })
            })
            .collect();
        Ok(v)
    })
    .unwrap_or_default()
}

/// Nouveau jeton pour le même accès (même nom, même rôle). L'ancien cesse
/// aussitôt de fonctionner.
pub fn renew(db: &Db, id: &str) -> anyhow::Result<String> {
    let tok = generate();
    let n = db.with(|c| c.execute("UPDATE tokens SET hash=?2 WHERE id=?1 AND revoked=0", params![id, hash(&tok)]))?;
    anyhow::ensure!(n == 1, "accès introuvable");
    Ok(tok)
}

pub fn revoke(db: &Db, id: &str) -> anyhow::Result<()> {
    db.with(|c| c.execute("UPDATE tokens SET revoked=1 WHERE id=?1", [id]))?;
    Ok(())
}

/// Jeton administrateur local, gardé dans un fichier protégé du dossier de
/// données : il permet d'ouvrir l'interface sur l'ordinateur de la radio.
pub fn local_admin_token(db: &Db, data_dir: &std::path::Path) -> anyhow::Result<String> {
    let f = data_dir.join("jeton-local.txt");
    if let Ok(t) = std::fs::read_to_string(&f) {
        let t = t.trim().to_string();
        if check(db, &t).is_some() {
            return Ok(t);
        }
    }
    let (_, tok) = create(db, "Ordinateur de la radio", Role::Admin)?;
    std::fs::write(&f, &tok)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600));
    }
    Ok(tok)
}
