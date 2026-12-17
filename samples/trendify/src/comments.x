model Comment ulid soft
  video Video
  user User
  parent Comment?
  reply_to User?
  body text
  status visible|held|removed = visible
  thunders_count int = 0
  replies_count int = 0
  is_pinned bool = false
  creator_liked bool = false
  replies [Comment]
  thunderers [User] link
  index (video, parent, created_at)
  client loaded [Comment] = []
  client replies_cursor text?
  client open bool = false
  manageable = me == user or me == video.user
  out id video_id parent_id body
    status?: status if manageable
    author: user
    reply_to: reply_to{id username} if not reply_to?.gone
    thunders_count replies_count is_pinned creator_liked
    by_creator: user == video.user
    thundered: me in thunderers
    can_delete: manageable
    can_pin: me == video.user and parent == null
    created_at

fn visible_comments(v Video) = Comment.where(video == v
  and (status == visible or me and status == held and user == me)
  and user_id not in blocked_ids(me) + muted_ids(me)
  and user.status != "banned")

fn check_creator(c Comment)
  check c.video.user == me else fail forbidden 403 msg "Only the creator can pin comments."

api /api/v1 plain
  get videos/:id/comments(sort top|newest = top) public
    v = viewable_video(id, me)
    q = visible_comments(v).where(parent == null)
    q = sort == top ? q.order(is_pinned desc, creator_liked desc, thunders_count desc, replies_count desc, id desc) : q.order(is_pinned desc, id desc)
    return q.cursor(20) meta {comments_count: v.comments_count, allow_comments: v.allow_comments}

  get comments/:comment/replies public
    v = viewable_video(comment.video_id, me)
    visible_comments(v).where(parent == comment).order(id).cursor(20)

  post videos/:id/comments(body text ..config.comment_max, parent_id text 26..26?, reply_to_user_id text 26..26?) rate comments
    check_terms()
    v = viewable_video(id, me)
    owner = v.user
    check v.allow_comments or me == owner else fail comments_off 403 msg "Comments are turned off for this video."
    check audience_allows(owner.prefs.who_can_comment, owner, me) else fail comments_limited 403 msg "The creator limited who can comment."
    hit = scan_text(body, "comments")
    check hit?.action != "block" else fail blocked_term 422 msg "Your comment contains words that aren’t allowed."
    hold = hit?.action == "review" or me != owner and matches_any(body, owner.prefs.comment_filters ?? [])
    parent = null
    reply_to = null
    if parent_id
      parent = Comment.where(video == v and status == visible).find(parent_id)
      check parent else fail not_found 404 msg "That comment was deleted."
      if parent.parent
        reply_to = parent.user
        parent = parent.parent
      else if reply_to_user_id
        reply_to = User.find(reply_to_user_id)
    c = transaction
      c = Comment.create(video: v, user: me, parent, reply_to, body, status: hold ? held : visible)
      if not hold
        parent?.inc(replies_count)
        v.inc(comments_count)
      c
    if not hold
      record_engagement(v, me, "comments")
      data = {video_id: v.id, excerpt: c.body.cut(80), thumbnail_path: v.thumbnail_path}
      notified = []
      if parent and parent.user != me
        notify(parent.user, "reply", me, "comment", c.id, data)
        notified.add(parent.user_id)
      if reply_to and reply_to.id not in notified
        notify(reply_to, "reply", me, "comment", c.id, data)
        notified.add(reply_to.id)
      if v.user_id not in notified
        notify(v.user, "comment", me, "comment", c.id, data)
        notified.add(v.user_id)
      for u in User.where(username in mentions(c.body))
        if u.id in notified or not audience_allows(u.prefs.who_can_mention, u, me): continue
        Mention.create(user: u, mentionable_type: "comment", mentionable_id: c.id)
        notify(u, "mention", me, "comment", c.id, data)
    return c status 201

  delete comments/:comment
    check me == comment.user or me == comment.video.user else fail forbidden 403
    transaction
      removed = comment.status == visible ? 1 : 0
      if comment.parent
        if removed: comment.parent.dec(replies_count)
      else
        removed += comment.replies.count(status == visible)
        comment.replies.delete
      if removed: comment.video.dec(comments_count, removed)
      comment.delete
    {deleted: true}

  put comments/:comment/thunder rate reactions
    check comment.status == visible else fail not_found 404
    viewable_video(comment.video_id, me)
    if comment.thunderers.add(me)
      comment.inc(thunders_count)
      if comment.video.user == me: comment.update(creator_liked: true)
      notify(comment.user, "comment_thunder", me, "comment", comment.id, {video_id: comment.video_id, excerpt: comment.body.cut(60)}, "comment_thunder:{comment.id}")
    {thundered: true, thunders_count: comment.thunders_count, creator_liked: comment.creator_liked}

  delete comments/:comment/thunder
    if comment.thunderers.remove(me)
      comment.dec(thunders_count)
      if comment.video.user == me: comment.update(creator_liked: false)
    {thundered: false, thunders_count: comment.thunders_count}

  put comments/:comment/pin
    check_creator(comment)
    check not comment.parent else fail cannot_pin_reply 422 msg "Only top-level comments can be pinned."
    transaction
      Comment.where(video == comment.video and is_pinned).update(is_pinned: false)
      comment.update(is_pinned: true)
    {pinned: true}

  delete comments/:comment/pin
    check_creator(comment)
    comment.update(is_pinned: false)
    {pinned: false}

sheet Comments(video Video, on_count fn(int)) height 74%
  state sort top|newest = top
  state reply_to Comment? = null
  state sending = false
  state count int? = null
  state suggestions [UserSummary] = []
  state draft = editor()
  comments = paged get videos/{video.id}/comments(sort) on_first(r => count = r.meta.comments_count)
  shown = count ?? video.comments_count

  fn typing()
    m = draft.before_cursor.match(/@([A-Za-z0-9._]*)$/)
    if not m or not signed_in
      suggestions = []
      return
    debounce 250ms
      try
        suggestions = (get mentions/suggest(q: m[1])).data
      catch

  fn insert_mention(u UserSummary)
    draft.replace_before_cursor(/@[A-Za-z0-9._]*$/, "@{u.username} ")
    suggestions = []

  fn send()
    body = draft.text.trim
    if not body or sending or not need_login(): return
    sending = true
    try
      r = reply_to
      c = post videos/{video.id}/comments(body, parent_id: r ? r.parent_id ?? r.id : null, reply_to_user_id: r?.author.id)
      draft.clear
      if c.status == held: toast "Your comment is only visible to you for now."
      reply_to = null
      if not c.parent_id
        comments.insert_first(c)
      else
        p = comments.items.find(id == c.parent_id)
        if p
          p.loaded.add(c)
          p.replies_count += 1
          p.open = true
      if c.status != held
        count = shown + 1
        on_count(count)
      draft.unfocus
    catch e
      error e
    sending = false

  fn load_replies(c Comment)
    try
      r = get comments/{c.id}/replies(cursor: c.replies_cursor)
      known = c.loaded.map(id)
      c.loaded += r.data.filter(id not in known)
      c.replies_cursor = r.next_cursor
      c.open = true
    catch e
      error e

  fn toggle_thunder(c Comment)
    if not need_login(): return
    haptic light
    was = c.thundered
    c.thundered = not was
    c.thunders_count += was ? -1 : 1
    try
      if was
        delete comments/{c.id}/thunder
      else
        c.creator_liked = (put comments/{c.id}/thunder).creator_liked
    catch
      c.thundered = was
      c.thunders_count += was ? 1 : -1

  fn start_reply(c Comment)
    if not need_login(): return
    reply_to = c
    draft.focus

  fn toggle_pin(c Comment)
    try
      if c.is_pinned: delete comments/{c.id}/pin
      else: put comments/{c.id}/pin
      comments.refresh
    catch e
      error e

  fn delete_comment(c Comment)
    try
      delete comments/{c.id}
      if not c.parent_id
        comments.remove(id == c.id)
        count = max(0, (count ?? 1) - 1 - c.replies_count)
      else
        for p in comments.items
          if p.id == c.parent_id
            p.loaded = p.loaded.filter(id != c.id)
            p.replies_count = max(0, p.replies_count - 1)
        count = max(0, (count ?? 1) - 1)
      on_count(count ?? 0)
    catch e
      error e

  fn open_menu(c Comment)
    haptic select
    menu
      item videocam_outlined "Reply with a video" if signed_in and feature("video_replies") -> go "/remix" with remix_reply(c, video)
      item copy "Copy" -> copy c.body
      item (c.is_pinned ? "push_pin" : "push_pin_outlined") (c.is_pinned ? "Unpin" : "Pin comment") if c.can_pin -> toggle_pin(c)
      item delete_outline "Delete" error if c.can_delete -> delete_comment(c)
      item flag_outlined "Report" if not c.can_delete -> report_sheet("comment", c.id)

  component Tile(c Comment, reply = false)
    row gap 10 pad(reply ? 62 : 16, 10, 8, 4)
      on long_press -> open_menu(c)
      avatar c.author size(reply ? 28 : 36) -> if c.author.username: go "/user/{c.author.username}"
      col expand
        row gap 6
          text c.author.display_name muted bold 13 ellipsis
          VerifiedBadge(13) if c.author.is_verified
          tag "Creator" if c.by_creator
          icon push_pin 13 muted if c.is_pinned
        LinkText(c.reply_to and "@{c.reply_to.username}" not in c.body ? "@{c.reply_to.username} {c.body}" : c.body, size: 14.5)
        TranslateLink("comment", c.id)
        row gap 12
          text time_ago(c.created_at) muted 12
          text "Reply" muted bold 12 -> start_reply(c)
          icon bolt 14 color(thunder) if c.creator_liked
          text "by creator" muted 12 if c.creator_liked
          text "Only you can see this" muted italic 12 if c.status == held
      col
        icon_button bolt color(c.thundered ? thunder : muted) -> toggle_thunder(c)
        text compact(c.thunders_count) muted 12 if c.thunders_count > 0

  col
    row pad(16, 0, 8, 4)
      text "{compact(shown)} comments" bold 16 expand
      segmented sort top "Top" newest "Newest"
    divider
    list comments as c expand
      empty mode_comment_outlined (video.allow_comments ? "No comments yet" : "Comments are turned off") ("Start the conversation." if video.allow_comments)
      Tile(c)
      for r in c.loaded if c.open
        Tile(r, reply: true)
      button "View {c.replies_count - c.loaded.count} {c.replies_count - c.loaded.count == 1 ? "reply" : "replies"}" pad(62, 0, 0, 0) if c.replies_count > c.loaded.count -> load_replies(c)
    row scroll pad(8, 0, 8, 0) if suggestions
      for u in suggestions
        chip "@{u.username}" avatar u pad(4, 8, 4, 8) -> insert_mention(u)
    row bg surface_high pad(16, 0, 0, 0) if reply_to
      text "Replying to @{reply_to.author.username ?? ""}" 13 expand
      icon_button close 18 -> reply_to = null
    row safe pad(12, 6, 6, 6) if video.allow_comments or video.is_owner
      input draft hint "Write a comment…" lines 1..4 max 500 readonly(not signed_in) expand
        on tap -> need_login()
        on change -> typing()
      spinner 20 if sending
      icon_button send_rounded brand if not sending -> send()
    text "The creator turned off comments." pad 12 safe if not (video.allow_comments or video.is_owner)
