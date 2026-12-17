You are testing a new programming language called X, using nothing but its guide. Your job is to write one feature of an existing app in X.

Rules (they are the point of the test, so follow them strictly):
1. Read the guide in full first: C:\Users\a\Music\x-lang\docs\SPEC.md. It is the only documentation of X that exists.
2. Your project is C:\Users\a\Music\x-lang\blind-test\trendify-comments. It already has src\app.x and src\externs.x; read both. Write the feature in one new file: src\comments.x.
3. Read nothing else. Do not open, list or search any other folder under C:\Users\a\Music\x-lang (samples, proto, bench, docs other than SPEC.md, or other blind-test folders), and do not look for Trendify's original code or any other X code on this computer. The test is whether the guide alone is enough.
4. Do not run any commands: no X compiler is available to you. Use only Read (on the three files above) and Write (for your file).
5. Follow the guide's forms exactly. Write the feature as compactly as the guide allows, with no comments in the code. Where the guide doesn't cover something you need, choose the form most consistent with the guide and note it in your report, not in the code.

## The app
Trendify is a short-video app (a vertical video feed) with a Laravel-style JSON API and Android and iOS apps. Everything outside the comments feature already exists and is declared in src\externs.x:
- User: id (ULID text), username, display_name, avatar (image), is_verified (bool), status ("active" or "banned"), gone (bool: the account was deleted), prefs (JSON settings with who_can_comment (text), who_can_mention (text) and comment_filters (list of words)).
- Video: id (ULID text), user (its creator), comments_count (int), allow_comments (bool), thumbnail_path (text). In the apps a video also has is_owner (bool: the viewer is its creator).
- UserSummary: the user shape the apps receive (id, username, display_name, avatar, is_verified). A user sent through an `out` arrives in the apps as a UserSummary.
- Mention: user, mentionable_type (text), mentionable_id (text).
- viewable_video(id, viewer): loads a video the viewer may see, or fails with 404.
- blocked_ids(u) and muted_ids(u): ids of users hidden from u (blocked either way) and muted by u.
- audience_allows(setting, owner, u): whether u passes one of the owner's audience settings (such as who_can_comment).
- scan_text(body, area): null, or {action: "block" or "review", term} when the text contains a banned or flagged term.
- matches_any(body, words): whether the text contains any of the words.
- mentions(body): the @usernames in a text.
- notify(to, kind, actor, type, id, data, key): sends a notification; notifications with the same key collapse into one.
- record_engagement(video, user, kind): counts an engagement for trending.
- check_terms(): fails if the signed-in user hasn't accepted the latest terms.
- feature(name): whether a feature flag is on.
- remix_reply(comment, video): the route argument for replying to a comment with a video.
- report_sheet(type, id): an app action that opens the report sheet.
- Components: VerifiedBadge(size), LinkText(text, size) (text with tappable @mentions, #tags and links), TranslateLink(type, id) (a "See translation" link).
- The endpoint `get mentions/suggest(q)` returns a list of UserSummary for a username prefix.
The API is plain JSON under /api/v1 (no envelope), like the rest of Trendify. app.x has the rates `comments` and `reactions` and config comment_max = 500.

## The comments feature

Data. A comment has a ULID id and is soft-deleted. It belongs to a video and its author, and optionally to a parent comment; replies are one level deep (a reply to a reply is attached to the top-level comment and records whom it replies to, the reply_to user). It has a body; a status: visible, held (awaiting review, shown only to its author) or removed; thunders_count and replies_count (a "thunder" is a like); is_pinned; and creator_liked (the video's creator thundered it). A user can thunder a comment once. Index comments by (video, parent, created_at).

A comment in the API: id, video_id, parent_id, body, status (only when the viewer is the author or the video's creator), author (the user), reply_to ({id, username} of the replied-to user; left out when that account is gone), thunders_count, replies_count, is_pinned, creator_liked, by_creator (the author is the video's creator), thundered (the viewer thundered it), can_delete (the viewer is the author or the creator), can_pin (the viewer is the creator and the comment is top-level), created_at.

Which comments a viewer sees: visible ones, plus the viewer's own held ones; never comments by users in blocked_ids or muted_ids of the viewer, or by banned users.

Endpoints:
1. GET videos/:id/comments, public, with sort = top (default) or newest: the video's top-level comments that the viewer sees. "top" orders by pinned first, then creator-liked, then most thunders, then most replies, then newest; "newest" orders by pinned first, then newest. Cursor pages of 20, plus meta {comments_count, allow_comments} from the video.
2. GET comments/:comment/replies, public: the comment's replies that the viewer sees, oldest first, cursor pages of 20.
3. POST videos/:id/comments with body (at most comment_max characters), optional parent_id and reply_to_user_id (26-character ULIDs); rate "comments". The user must have accepted the terms, and the video must be viewable. If the video's comments are off and the poster isn't its creator: 403 comments_off "Comments are turned off for this video." If the creator's who_can_comment doesn't allow the poster: 403 comments_limited "The creator limited who can comment." If scan_text(body, "comments") says block: 422 blocked_term "Your comment contains words that aren't allowed." The comment is held when the scan says review, or when the poster isn't the creator and the body matches the creator's comment_filters. With parent_id: the parent must be a visible comment of this video, else 404 not_found "That comment was deleted."; if the parent is itself a reply, attach to its parent and set reply_to to the replied comment's author; otherwise reply_to comes from reply_to_user_id if given. In one transaction create the comment and, unless held, add 1 to the parent's replies_count and the video's comments_count. Unless held: record_engagement(video, poster, "comments"); notify the parent comment's author ("reply") unless it is the poster, then the reply_to user ("reply") and then the video's creator ("comment"), each at most once; the data is {video_id, excerpt (first 80 characters), thumbnail_path}; then for each @mentioned username that exists, wasn't notified yet and whose who_can_mention allows the poster: create a Mention (user, mentionable_type "comment", mentionable_id) and notify them ("mention"). Reply with the comment, status 201.
4. DELETE comments/:comment: only its author or the video's creator (403 otherwise). In one transaction: a visible reply takes 1 off its parent's replies_count; deleting a top-level comment also deletes its replies; the video's comments_count goes down by the number of visible comments removed; then delete the comment. Reply {deleted: true}.
5. PUT comments/:comment/thunder, rate "reactions": only visible comments (404 otherwise), and the video must be viewable. If the thunder is new: add 1 to thunders_count; if the viewer is the video's creator, set creator_liked; notify the author ("comment_thunder", data {video_id, excerpt of 60 characters}, key "comment_thunder:{comment id}"). Reply {thundered: true, thunders_count, creator_liked}.
6. DELETE comments/:comment/thunder: if the viewer had thundered it, remove the thunder, take 1 off thunders_count and, if the viewer is the creator, clear creator_liked. Reply {thundered: false, thunders_count}.
7. PUT comments/:comment/pin: only the video's creator (403 "Only the creator can pin comments."); only top-level comments (422 cannot_pin_reply "Only top-level comments can be pinned."); unpin the video's other comments and pin this one. Reply {pinned: true}. DELETE comments/:comment/pin: creator only; unpin; reply {pinned: false}.

The comment sheet in the apps: a sheet 74% of the screen high, opened from a video with the video and an on_count callback (called with the new count when it changes).
- Header: "{count} comments" in compact form (1.2K), bold 16 (the count comes from the first page's meta, before that from the video), and a Top/Newest switch.
- The list: infinite scroll and pull to refresh. Empty state: icon mode_comment_outlined, "No comments yet" with "Start the conversation.", or "Comments are turned off" when they are off.
- A comment: avatar (tap: go to "/user/{username}"); author display name (muted, bold, 13, one line), a verified badge, a "Creator" tag when by the creator, a pin icon when pinned; the body as LinkText, prefixed with "@username " when it replies to someone not already mentioned in it; TranslateLink; a row with the time ago, a "Reply" action, a thunder-colored bolt icon plus "by creator" when creator-liked, and "Only you can see this" (italic) when held; on the right a bolt icon button (thunder color when thundered, muted otherwise) with the compact count under it when above 0. Replies are indented 62 instead of 16 and have a 28 avatar instead of 36.
- Under a top-level comment: its loaded replies once opened, and a "View N replies" ("View 1 reply") button while not all are loaded, which loads the next page of replies and skips ones already shown.
- Long press a comment: a light selection haptic and a menu: "Reply with a video" (when signed in and feature "video_replies" is on: go to "/remix" with remix_reply(comment, video)), "Copy" (the body), "Pin comment" or "Unpin" (when can_pin), "Delete" in red (when can_delete), "Report" (otherwise: report_sheet("comment", id)).
- Thunder: needs sign-in; light haptic; update the icon and count at once, then call the API and take creator_liked from the reply; on an error silently undo.
- Input: "Write a comment…", 1 to 4 lines, at most 500 characters, read-only when signed out (tapping it asks to sign in). Typing "@prefix" right before the cursor shows mention suggestions after 250 ms of no typing (from mentions/suggest; ignore errors); tapping a suggestion (a chip with the avatar) replaces "@prefix" with "@username ". While replying, a bar "Replying to @username" with a close button. A send button in the brand color, or a spinner while sending.
- Sending: needs sign-in and non-empty text; post with parent_id (the target's parent, or the target itself) and reply_to_user_id (the target's author); clear the input; if held, toast "Your comment is only visible to you for now."; a new top-level comment goes to the top of the list, a reply is added under its parent (opened, replies_count + 1); unless held, the count goes up by 1 and on_count is called; show errors.
- Delete: call the API, then remove it from the list (top-level: count minus 1 and minus its replies; a reply: remove it from its parent's replies and take 1 off the parent's replies_count and the count) and call on_count.
- Pin and unpin: call the API and refresh the list.
- When comments are off and the viewer isn't the creator, "The creator turned off comments." replaces the input row.

When you're done, reply with: the file you wrote and its line count; every place where the guide didn't cover what you needed or was ambiguous (file:line, what you needed, what you wrote); and anything from the brief you left out, and why.