// @generated automatically by Diesel CLI.

diesel::table! {
    callers (tab, tab_started_at, host, native_id) {
        tab -> BigInt,
        tab_started_at -> Text,
        host -> Text,
        native_id -> Text,
        came_at -> Text,
    }
}

diesel::table! {
    copies (generation) {
        generation -> Nullable<BigInt>,
        plugin -> Text,
        revision -> Text,
        repository -> Text,
        subfolder -> Nullable<Text>,
        codex_home -> Nullable<Text>,
        folder -> Text,
        written_at -> Text,
    }
}

diesel::table! {
    copy_files (copy, path) {
        copy -> BigInt,
        path -> Text,
        digest -> Binary,
        executable -> Bool,
    }
}

diesel::table! {
    item_requests (id) {
        id -> Text,
        provider -> Text,
        scope -> Text,
        destination -> Text,
        title -> Text,
        kind -> Text,
        priority -> Text,
        affects -> Text,
        broken -> Bool,
        needs -> Text,
        problem -> Text,
        done_when -> Text,
        design -> Nullable<Text>,
        details -> Nullable<Text>,
        fields -> Text,
        parent -> Nullable<BigInt>,
        requested_at -> Text,
        state -> Text,
        attempted_at -> Nullable<Text>,
        detail -> Nullable<Text>,
        reference -> Nullable<BigInt>,
        url -> Nullable<Text>,
    }
}

diesel::table! {
    items (id) {
        id -> Text,
        name -> Text,
        host -> Text,
        thread -> Text,
        worktree -> Text,
        git_dir -> Text,
        title -> Nullable<Text>,
        state -> Text,
    }
}

diesel::table! {
    judgements (id) {
        id -> Text,
        host -> Text,
        native_id -> Text,
        door -> Text,
        digest -> Nullable<Binary>,
        work_kind -> Text,
        work -> Text,
        noticed_at -> Nullable<Text>,
        asked_at -> Nullable<Text>,
        place -> Nullable<Text>,
        lane -> Nullable<Text>,
        reason -> Nullable<Text>,
        tab_title -> Nullable<Text>,
        fork -> Bool,
        moves -> Bool,
        model -> Nullable<Text>,
        effort -> Nullable<Text>,
        answered_at -> Nullable<Text>,
    }
}

diesel::table! {
    lane_decisions (id) {
        id -> Text,
        lane -> Text,
        model -> Text,
        effort -> Text,
        reason -> Text,
        input_hash -> Text,
        thread -> Nullable<Text>,
    }
}

diesel::table! {
    launches (id) {
        id -> Nullable<BigInt>,
        launch_id -> Text,
        host -> Text,
        title -> Nullable<Text>,
        cwd -> Text,
        worktree -> Nullable<Text>,
        terminal_kind -> Nullable<Text>,
        terminal_id -> Nullable<Text>,
        wrapper_pid -> BigInt,
        wrapper_started_at -> Text,
        reference -> Nullable<BigInt>,
        parent -> Nullable<Text>,
        created_at -> Text,
        session -> Nullable<BigInt>,
        closing_requested_at -> Nullable<Text>,
        ended_at -> Nullable<Text>,
        end_reason -> Nullable<Text>,
        open -> Bool,
        copy_of -> Nullable<Text>,
    }
}

diesel::table! {
    loaded (copy, process, started, launch) {
        copy -> BigInt,
        process -> BigInt,
        started -> BigInt,
        held_at -> Text,
        launch -> Text,
    }
}

diesel::table! {
    marketplaces (repository, reference) {
        repository -> Text,
        reference -> Text,
        revision -> Text,
        etag -> Nullable<Text>,
        manifest -> Text,
        read_at -> Text,
    }
}

diesel::table! {
    messages (sequence) {
        sequence -> Nullable<BigInt>,
        id -> Text,
        host -> Text,
        native_id -> Text,
        body -> Text,
    }
}

diesel::table! {
    offers (transfer) {
        transfer -> Text,
        new_item -> Bool,
    }
}

diesel::table! {
    pr_decisions (id) {
        id -> Nullable<BigInt>,
        item -> Text,
        pr -> Text,
        revision -> Text,
        merge_oid -> Nullable<Text>,
        host -> Text,
        profile -> Text,
        thread -> Text,
        generation -> BigInt,
        kind -> Text,
        reason -> Text,
        delivery -> Text,
        dispatch_token -> Nullable<Text>,
    }
}

diesel::table! {
    pr_waits (item) {
        item -> Text,
        issue -> Text,
        pr -> Text,
        revision -> Text,
        host -> Text,
        profile -> Text,
        thread -> Text,
        generation -> BigInt,
        condition -> Text,
        state -> Text,
        last_error -> Nullable<Text>,
    }
}

diesel::table! {
    process_groups (leader, leader_started_at) {
        leader -> BigInt,
        leader_started_at -> Text,
        owner -> BigInt,
        owner_started_at -> Text,
        session -> Nullable<BigInt>,
    }
}

diesel::table! {
    receipts (message) {
        message -> Text,
        state -> Text,
        reply -> Nullable<Text>,
    }
}

diesel::table! {
    recipient_launches (transfer) {
        transfer -> Text,
        host -> Text,
        prompt -> Text,
        directory -> Text,
        history -> Text,
        copy_of -> Nullable<Text>,
    }
}

diesel::table! {
    reports (id) {
        id -> Nullable<BigInt>,
        recorded_at -> Text,
        host -> Nullable<Text>,
        native_id -> Nullable<Text>,
        tj_version -> Text,
        client_version -> Nullable<Text>,
        command -> Text,
        output -> Text,
    }
}

diesel::table! {
    restarts (id) {
        id -> Text,
        launch -> Text,
        host -> Text,
        native_id -> Text,
        reason -> Text,
        model -> Nullable<Text>,
        effort -> Nullable<Text>,
        asked_at -> Text,
        state -> Text,
        failure -> Nullable<Text>,
        ended_at -> Nullable<Text>,
        told -> Bool,
    }
}

diesel::table! {
    session_links (session, reference) {
        session -> BigInt,
        reference -> BigInt,
        role -> Text,
        linked_at -> Text,
    }
}

diesel::table! {
    session_resumes (session, source, destination) {
        session -> BigInt,
        source -> Text,
        destination -> Text,
    }
}

diesel::table! {
    session_standards (host, native_id) {
        host -> Text,
        native_id -> Text,
        digest -> Binary,
    }
}

diesel::table! {
    sessions (id) {
        id -> Nullable<BigInt>,
        host -> Text,
        native_id -> Text,
        cwd -> Text,
        worktree -> Nullable<Text>,
        terminal_kind -> Nullable<Text>,
        terminal_id -> Nullable<Text>,
        wrapper_pid -> Nullable<BigInt>,
        wrapper_started_at -> Nullable<Text>,
        title -> Nullable<Text>,
        parent -> Nullable<Text>,
        launch_id -> Nullable<Text>,
        started_at -> Text,
        closing_requested_at -> Nullable<Text>,
        ended_at -> Nullable<Text>,
        end_reason -> Nullable<Text>,
    }
}

diesel::table! {
    subagents (id) {
        id -> Text,
        tab -> BigInt,
        tab_started_at -> Text,
        host -> Text,
        native_id -> Text,
        folder -> Text,
        asked_at -> Text,
        state -> Text,
        message -> Nullable<Text>,
        refused -> Nullable<Text>,
        failure -> Nullable<Text>,
        ended_at -> Nullable<Text>,
        read -> Bool,
    }
}

diesel::table! {
    tracker_references (id) {
        id -> Nullable<BigInt>,
        provider -> Text,
        scope -> Text,
        native_id -> Text,
    }
}

diesel::table! {
    transfer_assignments (host, native_id) {
        host -> Text,
        native_id -> Text,
        transfer -> Text,
    }
}

diesel::table! {
    transfers (id) {
        id -> Text,
        item -> Text,
        sender -> Text,
        requested_thread -> Nullable<Text>,
        receiver -> Nullable<Text>,
        next_action -> Text,
        state -> Text,
        detail -> Nullable<Text>,
        action_message -> Nullable<Text>,
        action_error -> Nullable<Text>,
    }
}

diesel::table! {
    worktree_claims (path) {
        path -> Text,
        session -> BigInt,
        launch_id -> Nullable<Text>,
        claimed_at -> Text,
    }
}

diesel::table! {
    worktree_ids (item) {
        item -> Text,
        device -> Text,
        inode -> Text,
    }
}

diesel::joinable!(copy_files -> copies (copy));
diesel::joinable!(launches -> sessions (session));
diesel::joinable!(launches -> tracker_references (reference));
diesel::joinable!(loaded -> copies (copy));
diesel::joinable!(offers -> transfers (transfer));
diesel::joinable!(pr_decisions -> pr_waits (item));
diesel::joinable!(pr_waits -> items (item));
diesel::joinable!(recipient_launches -> transfers (transfer));
diesel::joinable!(session_links -> sessions (session));
diesel::joinable!(session_links -> tracker_references (reference));
diesel::joinable!(session_resumes -> sessions (session));
diesel::joinable!(subagents -> judgements (id));
diesel::joinable!(transfer_assignments -> transfers (transfer));
diesel::joinable!(transfers -> items (item));
diesel::joinable!(worktree_claims -> sessions (session));
diesel::joinable!(worktree_ids -> items (item));

diesel::allow_tables_to_appear_in_same_query!(
    callers,
    copies,
    copy_files,
    item_requests,
    items,
    judgements,
    lane_decisions,
    launches,
    loaded,
    marketplaces,
    messages,
    offers,
    pr_decisions,
    pr_waits,
    process_groups,
    receipts,
    recipient_launches,
    reports,
    restarts,
    session_links,
    session_resumes,
    session_standards,
    sessions,
    subagents,
    tracker_references,
    transfer_assignments,
    transfers,
    worktree_claims,
    worktree_ids,
);
