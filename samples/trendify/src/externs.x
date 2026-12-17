# Not counted: generic Trendify code the comment slice calls. The Laravel and Flutter counts
# leave the same code out (VideoController::findViewable, Relationships, TextGuard, Notifier,
# Stats, Mention, Avatar, LinkText, TranslateLink, VerifiedBadge, showReportSheet, RemixArgs).
extern model User
extern model Video
extern model Mention
extern type UserSummary
extern fn viewable_video(id text, viewer User?) Video
extern fn blocked_ids(u User?) [text]
extern fn muted_ids(u User?) [text]
extern fn audience_allows(setting text, owner User, u User?) bool
extern fn scan_text(body text, area text) json?
extern fn matches_any(body text, filters [text]) bool
extern fn mentions(body text) [text]
extern fn notify(to User, kind text, actor User, type text, id text, data json, key text? = null)
extern fn record_engagement(v Video, u User, kind text)
extern fn check_terms()
extern fn feature(name text) bool
extern fn remix_reply(c Comment, v Video) json
extern fn report_sheet(type text, id text)
extern component VerifiedBadge(size num)
extern component LinkText(text text, size num = 14)
extern component TranslateLink(type text, id text)
extern api /api/v1 plain
  get mentions/suggest(q text)
