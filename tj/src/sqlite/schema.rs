// @generated automatically by Diesel CLI.

diesel::table! {
    checks (item, attempt) {
        item -> Text,
        attempt -> BigInt,
        revision -> Text,
        status -> Text,
        exit_code -> BigInt,
        output -> Text,
        delivery -> Text,
    }
}

diesel::table! {
    deliveries (id) {
        id -> Nullable<Text>,
        thread -> Text,
        directory -> Text,
        prompt -> Text,
        state -> Text,
        reply -> Nullable<Text>,
    }
}

diesel::table! {
    intakes (name) {
        name -> Nullable<Text>,
        task -> Text,
        delivery -> Text,
    }
}

diesel::table! {
    item_requests (id) {
        id -> Nullable<Text>,
        provider -> Text,
        scope -> Text,
        destination -> Text,
        title -> Text,
        description -> Text,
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
        id -> Nullable<Text>,
        name -> Text,
        thread -> Text,
        directory -> Text,
        worktree -> Text,
        git_dir -> Text,
        command -> Text,
        phase -> Text,
        hold -> Nullable<Text>,
        last_error -> Nullable<Text>,
        host -> Text,
    }
}

diesel::table! {
    lane_decisions (id) {
        id -> Nullable<Text>,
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
        item -> Nullable<Text>,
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
    receipts (message) {
        message -> Text,
    }
}

diesel::table! {
    recipient_launches (transfer) {
        transfer -> Nullable<Text>,
        host -> Text,
        prompt -> Text,
        directory -> Text,
        history -> Text,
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
    terminal_offers (id) {
        id -> Nullable<Text>,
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
    transfers (id) {
        id -> Nullable<Text>,
        item -> Text,
        sender -> Text,
        requested_thread -> Nullable<Text>,
        receiver -> Nullable<Text>,
        next_action -> Text,
        state -> Text,
        detail -> Nullable<Text>,
        action_delivery -> Nullable<Text>,
        action_error -> Nullable<Text>,
    }
}

diesel::table! {
    worktree_claims (path) {
        path -> Nullable<Text>,
        session -> BigInt,
        launch_id -> Nullable<Text>,
        claimed_at -> Text,
    }
}

diesel::table! {
    worktree_ids (item) {
        item -> Nullable<Text>,
        device -> Text,
        inode -> Text,
    }
}

diesel::view! {
    pr_deliverable {
        id -> Nullable<BigInt>,
        item_key -> Nullable<Text>,
        item -> Nullable<Text>,
        pr -> Nullable<Text>,
        revision -> Nullable<Text>,
        reason -> Nullable<Text>,
        host -> Nullable<Text>,
        profile -> Nullable<Text>,
        thread -> Nullable<Text>,
        delivery -> Nullable<Text>,
    }
}

diesel::view! {
    pr_eligible {
        item -> Nullable<Text>,
        name -> Nullable<Text>,
        issue -> Nullable<Text>,
        pr -> Nullable<Text>,
        revision -> Nullable<Text>,
        generation -> Nullable<BigInt>,
        host -> Nullable<Text>,
        profile -> Nullable<Text>,
        thread -> Nullable<Text>,
    }
}

diesel::view! {
    pr_wait_snapshot {
        item -> Nullable<Text>,
        issue -> Nullable<Text>,
        pr -> Nullable<Text>,
        revision -> Nullable<Text>,
        generation -> Nullable<BigInt>,
        state -> Nullable<Text>,
        condition -> Nullable<Text>,
        review_requested -> Nullable<Bool>,
        merge_oid -> Nullable<Text>,
    }
}

diesel::joinable!(checks -> deliveries (delivery));
diesel::joinable!(checks -> items (item));
diesel::joinable!(intakes -> deliveries (delivery));
diesel::joinable!(intakes -> items (name));
diesel::joinable!(launches -> sessions (session));
diesel::joinable!(launches -> tracker_references (reference));
diesel::joinable!(pr_decisions -> pr_waits (item));
diesel::joinable!(pr_waits -> items (item));
diesel::joinable!(recipient_launches -> transfers (transfer));
diesel::joinable!(session_links -> sessions (session));
diesel::joinable!(session_links -> tracker_references (reference));
diesel::joinable!(session_resumes -> sessions (session));
diesel::joinable!(terminal_offers -> transfers (id));
diesel::joinable!(transfers -> deliveries (action_delivery));
diesel::joinable!(transfers -> items (item));
diesel::joinable!(worktree_claims -> sessions (session));
diesel::joinable!(worktree_ids -> items (item));

diesel::allow_tables_to_appear_in_same_query!(
    checks,
    deliveries,
    intakes,
    item_requests,
    items,
    lane_decisions,
    launches,
    messages,
    pr_decisions,
    pr_waits,
    receipts,
    recipient_launches,
    reports,
    session_links,
    session_resumes,
    sessions,
    terminal_offers,
    tracker_references,
    transfers,
    worktree_claims,
    worktree_ids,
    pr_deliverable,
    pr_eligible,
    pr_wait_snapshot,
);
