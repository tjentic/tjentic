//! Stores as earlier builds left them, held open and locked as those builds hold them.

use std::{
    fs::{self, File},
    path::Path,
};

use diesel::{connection::SimpleConnection, sqlite::SqliteConnection};

use super::{open, read_only};

/// The schema the builds from 5 to 23 Dec 2026 built.
pub(super) const DECEMBER_5: &str = include_str!("fixtures/stores/20261205.sql");

/// A row in every table of [`DECEMBER_5`], a copy whose number was the highest and is gone.
pub(super) const ROWS: &str = "
INSERT INTO tracker_references VALUES(3,'github','github.com/paper/widget','7');
INSERT INTO sessions(id,host,native_id,cwd,launch_id,started_at) VALUES(5,'claude','019a0000-0000-7000-8000-0000000000a1','/work','11111111-1111-4111-8111-111111111111','2026-12-08T09:00:00Z');
INSERT INTO session_links VALUES(5,3,'owner','2026-12-08T09:00:00Z');
INSERT INTO launches(id,launch_id,host,title,cwd,wrapper_pid,wrapper_started_at,reference,created_at,session,open) VALUES(8,'11111111-1111-4111-8111-111111111111','claude','#7 Widget','/work',1,'2026-12-08T09:00:00Z',3,'2026-12-08T09:00:00Z',5,1);
INSERT INTO launches(id,launch_id,host,cwd,wrapper_pid,wrapper_started_at,created_at) VALUES(9,'22222222-2222-4222-8222-222222222222','claude','/work',1,'2026-12-08T09:00:00Z','2026-12-08T09:00:00Z');
INSERT INTO worktree_claims VALUES('/work',5,'11111111-1111-4111-8111-111111111111','2026-12-08T09:00:00Z');
INSERT INTO session_resumes VALUES(5,'22222222-2222-4222-8222-222222222222','11111111-1111-4111-8111-111111111111');
INSERT INTO items(id,name,host,thread,worktree,git_dir,title) VALUES('one','widget','claude','019a0000-0000-7000-8000-0000000000a1','/work','/work/.git','Widget');
INSERT INTO worktree_ids VALUES('one','1','2');
INSERT INTO item_requests(id,provider,scope,destination,title,description,fields,requested_at,state) VALUES('request','github','github.com/paper/widget','issues','Old','No type','{}','2026-12-08T09:00:00Z','requested');
INSERT INTO messages VALUES(4,'019a0000-0000-7000-8000-0000000000b1','claude','019a0000-0000-7000-8000-0000000000a1','carry on');
INSERT INTO receipts VALUES('019a0000-0000-7000-8000-0000000000b1','delivered','ok');
INSERT INTO transfers(id,item,sender,next_action,action_message) VALUES('transfer','one','claude:019a0000-0000-7000-8000-0000000000a1','review it','019a0000-0000-7000-8000-0000000000b1');
INSERT INTO offers VALUES('transfer',1);
INSERT INTO recipient_launches VALUES('transfer','codex','review it','/work','[]');
INSERT INTO lane_decisions VALUES('lane','L4','opus','high','ordinary','hash',NULL);
INSERT INTO pr_waits(item,issue,pr,revision,host,profile,thread) VALUES('one','https://github.com/paper/widget/issues/7','https://github.com/paper/widget/pull/17','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','claude','/profile','019a0000-0000-7000-8000-0000000000a1');
INSERT INTO pr_decisions(id,item,pr,revision,host,profile,thread,generation,kind,reason,delivery) VALUES(6,'one','https://github.com/paper/widget/pull/17','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','claude','/profile','019a0000-0000-7000-8000-0000000000a1',1,'review','look','pending');
INSERT INTO reports(id,recorded_at,tj_version,command,output) VALUES(12,'2026-12-08T09:00:00Z','0.1.0','tj claude','it failed');
INSERT INTO trusted_folders VALUES('/profile','/work',1,'2026-12-08T09:00:00Z');
INSERT INTO process_groups VALUES(1,'2026-12-08T09:00:00Z',1,'2026-12-08T09:00:00Z',1);
INSERT INTO marketplace VALUES(1,'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb',NULL,'{}','2026-12-08T09:00:00Z');
INSERT INTO copies VALUES(2,'example','cccccccccccccccccccccccccccccccccccccccc','paper/example',NULL,NULL,'/copies/2','2026-12-08T09:00:00Z');
INSERT INTO copies VALUES(30,'example','dddddddddddddddddddddddddddddddddddddddd','paper/example',NULL,NULL,'/copies/30','2026-12-08T09:00:00Z');
DELETE FROM copies WHERE generation = 30;
INSERT INTO copy_files VALUES(2,'README.md',x'00ff',0);
INSERT INTO loaded VALUES(2,1,1,'2026-12-08T09:00:00Z');
";

/// The store of every build before the ones that name it for its schema.
pub(super) const FIRST: &str = "store.sqlite3";

/// An older build that has its store open: the connection, and the lock it holds shared for as
/// long as it runs.
pub(super) struct Older {
    pub(super) db: SqliteConnection,
    pub(super) lock: File,
}

impl Older {
    /// The store of a build from 5 to 23 Dec 2026, in the state folder `state`, with no records.
    pub(super) fn december_5(state: &Path) -> Self {
        Self::built(state, &["20261205000000"], DECEMBER_5)
    }

    /// The store in `state` that a build whose migrations are `versions` made by running `schema`.
    pub(super) fn built(state: &Path, versions: &[&str], schema: &str) -> Self {
        fs::create_dir_all(state).unwrap();
        let mut db = open(&state.join(FIRST));
        db.batch_execute("CREATE TABLE __diesel_schema_migrations(version VARCHAR(50) PRIMARY KEY NOT NULL, run_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP);")
            .unwrap();
        db.batch_execute(schema).unwrap();
        for version in versions {
            db.batch_execute(&format!(
                "INSERT INTO __diesel_schema_migrations(version) VALUES('{version}')"
            ))
            .unwrap();
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(state.join("store.sqlite3.lock"))
            .unwrap();
        lock.lock_shared().unwrap();
        Self { db, lock }
    }
}

/// Make this build's store in `state` an earlier build's, by its name: whatever has it open keeps
/// it open, as an earlier build's sessions and runtime do.
pub(super) fn outdate(state: &Path) {
    fs::rename(super::store_file(state), state.join(FIRST)).unwrap();
}

/// Whether the store of the builds before this one, in `state`, was sealed by an update.
pub(super) fn is_sealed(state: &Path) -> bool {
    use diesel::{RunQueryDsl, dsl, sql_types::BigInt};
    let sealed: i64 = dsl::sql::<BigInt>(
        "SELECT count(*) FROM __diesel_schema_migrations WHERE version LIKE 'moved to %'",
    )
    .get_result(&mut read_only(&state.join(FIRST)))
    .unwrap();
    sealed == 1
}
