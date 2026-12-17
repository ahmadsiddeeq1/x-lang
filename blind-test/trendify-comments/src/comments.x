model Comment ulid soft
  video Video
  user User
  parent Comment? on delete cascade
  reply_to User?
  body text ..config.comment_max
  status visible|held|removed = visible
  thunders_count int = 0
  replies_count int = 0
  is_pinned bool = false
  creator_liked bool = false
  replies [Comment]
  thunders [User] link
  index (video, parent, created_at)
  fn can_delete(u User?) = u == user or u == video.user
  fn seen_by(u User?) = (status == visible or (status == held and user == u)) and user.status != "banned" and user_id not in blocked_ids(u) and user_id not in muted_ids(u)
  client loaded [Comment] = []
  client next_cursor text?
  out id video_id parent_id body
    status?: status if can_delete(me)
    author: user
    reply_to?: reply_to{id username} if not reply_to?.gone
    thunders_count replies_count is_pinned creator_liked
    by_creator: user == video.user
    thundered: me in thunders
    can_delete: can_delete(me)
    can_pin: me == video.user and parent == null
    created_at

api /api/v1 plain
  get videos/:id/comments(sort top|newest = top) public
    v = viewable_video(id, me)
    q = Comment.where(video == v and parent == null and seen_by(me))
    q = sort == top ? q.order(is_pinned desc, creator_liked desc, thunders_count desc, replies_count desc, created_at desc) : q.order(is_pinned desc, created_at desc)
    return q.cursor(20) meta v{comments_count allow_comments}
  get comments/:comment/replies public
    comment.replies.where(seen_by(me)).order(created_at).cursor(20)
  post videos/:id/comments(body text ..config.comment_max, parent_id text 26..26?, reply_to_user_id text 26..26?) rate comments
    check_terms()
    v = viewable_video(id, me)
    check v.allow_comments or me == v.user else fail comments_off 403 msg "Comments are turned off for this video."
    check audience_allows("who_can_comment", v.user, me) else fail comments_limited 403 msg "The creator limited who can comment."
    s = scan_text(body, "comments")
    check s?.action != "block" else fail blocked_term 422 msg "Your comment contains words that aren't allowed."
    hold = s?.action == "review" or (me != v.user and matches_any(body, v.user.prefs.comment_filters ?? []))
    p = Comment.where(video == v and status == visible).find(parent_id)
    check p or not parent_id else fail not_found 404 msg "That comment was deleted."
    to = p?.parent ? p.user : User.find(reply_to_user_id) if p
    p = p?.parent ?? p
    c = transaction
      if not hold
        p?.inc(replies_count)
        v.inc(comments_count)
      Comment.create(video: v, user: me, parent: p, reply_to: to, body, status: hold ? held : visible)
    if not hold
      record_engagement(v, me, "comments")
      d = {video_id: v.id, excerpt: body.cut(80), thumbnail_path: v.thumbnail_path}
      sent = [me]
      for u, i in [p?.user, to, v.user]
        if u and u not in sent
          notify(u, i < 2 ? "reply" : "comment", me, "comment", c.id, d)
          sent += [u]
      for name in mentions(body)
        u = User.find(username: name)
        if u and u not in sent and audience_allows("who_can_mention", u, me)
          Mention.create(user: u, mentionable_type: "comment", mentionable_id: c.id)
          notify(u, "mention", me, "comment", c.id, d)
          sent += [u]
    return c status 201
  delete comments/:comment
    check comment.can_delete(me) else fail forbidden 403
    transaction
      n = comment.status == visible ? 1 : 0
      if comment.parent: comment.parent.dec(replies_count, n)
      else
        n += comment.replies.count(status == visible)
        comment.replies.delete
      comment.video.dec(comments_count, n)
      comment.delete
    {deleted: true}
  put comments/:comment/thunder rate reactions
    check comment.status == visible else fail not_found 404
    v = viewable_video(comment.video_id, me)
    if comment.thunders.add(me)
      comment.inc(thunders_count)
      if me == v.user: comment.update(creator_liked: true)
      notify(comment.user, "comment_thunder", me, "comment", comment.id, {video_id: v.id, excerpt: comment.body.cut(60)}, "comment_thunder:{comment.id}")
    {...comment{thunders_count creator_liked}, thundered: true}
  delete comments/:comment/thunder
    if comment.thunders.remove(me)
      comment.dec(thunders_count)
      if me == comment.video.user: comment.update(creator_liked: false)
    {...comment{thunders_count}, thundered: false}
  put comments/:comment/pin
    check me == comment.video.user else fail forbidden 403 msg "Only the creator can pin comments."
    check comment.parent == null else fail cannot_pin_reply 422 msg "Only top-level comments can be pinned."
    Comment.where(video == comment.video and is_pinned and id != comment.id).update(is_pinned: false)
    comment.update(is_pinned: true)
    {pinned: true}
  delete comments/:comment/pin
    check me == comment.video.user else fail forbidden 403
    comment.update(is_pinned: false)
    {pinned: false}

sheet Comments(video Video, on_count fn(int)) height 74%
  state sort top|newest = top
  state draft = editor()
  state target Comment? = null
  state found [UserSummary] = []
  state sending = false
  state total = video.comments_count
  items = paged get videos/{video.id}/comments(sort) on_first(r => set_total(r.meta.comments_count))
  allowed = items.meta?.allow_comments ?? video.allow_comments
  fn set_total(n int)
    total = n
    on_count(n)
  fn send()
    if not need_login() or not draft.text.trim: return
    sending = true
    try
      c = post videos/{video.id}/comments(body: draft.text, parent_id: target?.parent_id ?? target?.id, reply_to_user_id: target?.author.id)
      draft.clear
      target = null
      if c.status == held: toast "Your comment is only visible to you for now."
      else: set_total(total + 1)
      if not c.parent_id: items.insert_first(c)
      p = items.items.find(id == c.parent_id)
      if p
        p.loaded += [c]
        p.replies_count += 1
    catch e
      error e
    sending = false
  fn suggest()
    debounce 250ms
      m = draft.before_cursor.match(/@([\w.]+)$/)
      try
        found = m ? get mentions/suggest(q: m[0]) : []
      catch
  fn pick(u UserSummary)
    draft.replace_before_cursor(/@[\w.]+$/, "@{u.username} ")
    found = []
  fn respond(c Comment)
    target = c
    draft.focus
  fn react(c Comment)
    if not need_login(): return
    haptic light
    liked = not c.thundered
    c.thundered = liked
    c.thunders_count += liked ? 1 : -1
    try
      r = liked ? put comments/{c.id}/thunder : delete comments/{c.id}/thunder
      c.creator_liked = r.creator_liked ?? c.creator_liked
    catch
      c.thundered = not liked
      c.thunders_count -= liked ? 1 : -1
  fn more(c Comment)
    r = get comments/{c.id}/replies(cursor: c.next_cursor)
    ids = c.loaded.map(id)
    c.loaded += r.data.filter(id not in ids)
    c.next_cursor = r.next_cursor
  fn remove(c Comment)
    delete comments/{c.id}
    p = items.items.find(id == c.parent_id)
    if p
      p.loaded = p.loaded.filter(id != c.id)
      p.replies_count -= 1
      set_total(total - 1)
    else
      items.remove(id == c.id)
      set_total(total - 1 - c.replies_count)
  fn pin(c Comment)
    if c.is_pinned: delete comments/{c.id}/pin
    else: put comments/{c.id}/pin
    items.refresh
  fn options(c Comment)
    haptic select
    menu
      item videocam_outlined "Reply with a video" if signed_in and feature("video_replies") -> go "/remix" with remix_reply(c, video)
      item content_copy "Copy" -> copy c.body
      item push_pin_outlined (c.is_pinned ? "Unpin" : "Pin comment") if c.can_pin -> pin(c)
      item delete_outline "Delete" error if c.can_delete -> remove(c)
      item flag_outlined "Report" if not c.can_delete -> report_sheet("comment", c.id)
  component Tile(c Comment, reply = false)
    rest = c.replies_count - c.loaded.count
    col
      row pad(reply ? 62 : 16, 8, 16, 8) gap 10
        on long_press -> options(c)
        avatar c.author size(reply ? 28 : 36) -> go "/user/{c.author.username}"
        col gap 2 expand
          row gap 4
            text c.author.display_name muted bold 13 ellipsis
            VerifiedBadge(12) if c.author.is_verified
            tag "Creator" if c.by_creator
            icon push_pin 12 muted if c.is_pinned
          LinkText(c.reply_to and "@{c.reply_to.username}" not in c.body ? "@{c.reply_to.username} {c.body}" : c.body)
          TranslateLink("comment", c.id)
          row gap 12
            text time_ago(c.created_at) muted 12
            text "Reply" muted bold 12 -> respond(c)
            row gap 2 if c.creator_liked
              icon bolt 12 thunder
              text "by creator" muted 12
            text "Only you can see this" muted italic 12 if c.status == held
        col center
          icon_button bolt color(c.thundered ? thunder : muted) -> react(c)
          text compact(c.thunders_count) muted 12 if c.thunders_count > 0
      for r in c.loaded
        Tile(r, true)
      button (rest == 1 ? "View 1 reply" : "View {rest} replies") pad(62, 0, 16, 8) if rest > 0 -> more(c)
  col
    row pad 16
      text "{compact(total)} comments" bold 16 expand
      segmented sort top "Top" newest "Newest"
    list items as c expand
      empty mode_comment_outlined "No comments yet" "Start the conversation." if allowed
      empty mode_comment_outlined "Comments are turned off" if not allowed
      Tile(c)
    row pad(16, 0, 8, 0) if target
      text "Replying to @{target.author.username}" muted expand
      icon_button close -> target = null
    row gap 8 pad(12, 0, 12, 0) scroll if found
      for u in found
        chip "@{u.username}" avatar u -> pick(u)
    row gap 8 pad 12 safe if allowed or video.is_owner
      input draft hint "Write a comment…" lines 1..4 max 500 readonly(not signed_in) expand -> need_login()
        on change -> suggest()
      spinner 20 if sending
      icon_button send brand if not sending -> send()
    text "The creator turned off comments." muted center pad 16 safe if not allowed and not video.is_owner
