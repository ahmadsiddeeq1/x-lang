// The X app runtime for iOS: icons. X names icons by their Material Symbols names (the web draws them with that
// font); iOS draws the nearest SF Symbol. Every X app uses this same file.
import UIKit

enum Icons {
    private static let lock = NSLock()
    private static var found: [String: String?] = [:]
    private static let table: [String: [String]] = {
        var m: [String: [String]] = [:]
        for line in TABLE.split(separator: "\n") {
            let w = line.split(separator: " ").map(String.init)
            if w.count > 1 { m[w[0]] = Array(w.dropFirst()) }
        }
        return m
    }()

    /// `flag_outlined`, `send_rounded`: names in Flutter's style draw the plain icon (as on the web).
    static func base(_ name: String) -> String {
        for suf in ["_outlined", "_outline", "_rounded", "_sharp", "_filled"] where name.count > suf.count && name.hasSuffix(suf) {
            return String(name.dropLast(suf.count))
        }
        return name
    }

    /// The SF Symbol an icon name draws: the table's choices (the first this iOS has), else the name with dots
    /// for its underscores (`arrow_left` is `arrow.left`); nil draws a dot.
    static func symbol(_ name: String) -> String? {
        lock.lock()
        defer { lock.unlock() }
        if let hit = found[name] { return hit }
        let b = base(name)
        var tries = (table[name] ?? []) + (table[b] ?? [])
        tries.append(b.replacingOccurrences(of: "_", with: "."))
        var out: String? = nil
        for t in tries where UIImage(systemName: t) != nil {
            out = t
            break
        }
        found.updateValue(out, forKey: name)
        return out
    }

    /// Icons that point one way are mirrored in right-to-left apps, the same set as on the web and Android
    /// (symbols named backward or forward turn around by themselves).
    static func mirrored(_ name: String, _ symbol: String) -> Bool {
        if symbol.contains("backward") || symbol.contains("forward") || symbol.contains("leading") || symbol.contains("trailing") {
            return false
        }
        return MIRRORED.contains(base(name))
    }

    /// `more_vert`: the three dots stand up.
    static func turn(_ name: String) -> Double {
        return base(name) == "more_vert" ? 90 : 0
    }

    private static let MIRRORED: Set<String> = Set("""
accessible accessible_forward add_to_home_screen airplane_ticket align_horizontal_left align_horizontal_right
alt_route announcement arrow_back arrow_back_ios arrow_forward arrow_forward_ios arrow_left arrow_right
arrow_right_alt article assignment assignment_return assistant_direction backspace battery_unknown
bluetooth_searching branding_watermark call_made call_merge call_missed call_missed_outgoing call_received
call_split chat chrome_reader_mode comment compare_arrows contact_support directions_bike directions_run
directions_walk drive_file_move dvr event_note exit_to_app fact_check featured_play_list featured_video feed
follow_the_signs format_align_left format_align_right format_indent_decrease format_indent_increase
format_list_bulleted format_textdirection_l_to_r format_textdirection_r_to_l forward forward_to_inbox grading
help help_center help_outline input insert_comment insert_drive_file keyboard_arrow_left keyboard_arrow_right
keyboard_backspace keyboard_return keyboard_tab label label_important label_off last_page launch library_books
list list_alt live_help login logout manage_search menu_book menu_open merge_type message missed_video_call
mobile_screen_share more multiline_chart navigate_before navigate_next next_plan next_week not_listed_location
note note_add notes offline_share open_in_new outbound phone_callback phone_forwarded phone_missed
playlist_add playlist_add_check playlist_play queue_music read_more receipt_long redo reply reply_all
rotate_left rotate_right rtt rule schedule_send screen_share segment send send_and_archive send_to_mobile
short_text shortcut show_chart sort speaker_notes star_half sticky_note_2 stop_screen_share subject
text_snippet toc trending_down trending_flat trending_up undo view_list view_quilt view_sidebar volume_down
volume_mute volume_off volume_up wrap_text wysiwyg
""".split(whereSeparator: { $0 == " " || $0 == "\n" }).map(String.init))

    /// Material name, then the SF Symbols that draw it, nearest first.
    private static let TABLE = """
home house
house house
cottage house
home_app_logo house
family_home house
menu line.3.horizontal
dehaze line.3.horizontal
reorder line.3.horizontal
drag_handle line.3.horizontal
drag_indicator line.3.horizontal
more_vert ellipsis
more_horiz ellipsis
more ellipsis
apps square.grid.3x3
widgets square.grid.2x2
category square.grid.2x2
grid_view square.grid.2x2
dashboard square.grid.2x2
space_dashboard square.grid.2x2
dashboard_customize square.grid.2x2
view_module square.grid.2x2
view_list list.bullet.rectangle
list_alt list.bullet.rectangle
view_agenda rectangle.grid.1x2
view_stream rectangle.grid.1x2
view_day rectangle.grid.1x2
view_week rectangle.split.3x1
view_column rectangle.split.3x1
view_carousel rectangle.stack
table_chart tablecells
table_rows tablecells
table_view tablecells
grid_on grid square.grid.3x3
arrow_back arrow.backward arrow.left
arrow_forward arrow.forward arrow.right
arrow_upward arrow.up
arrow_downward arrow.down
arrow_left arrowtriangle.backward.fill arrowtriangle.left.fill
arrow_right arrowtriangle.forward.fill arrowtriangle.right.fill
arrow_right_alt arrow.forward arrow.right
north arrow.up
south arrow.down
east arrow.right
west arrow.left
north_east arrow.up.right
north_west arrow.up.left
south_east arrow.down.right
south_west arrow.down.left
arrow_back_ios chevron.backward chevron.left
arrow_back_ios_new chevron.backward chevron.left
arrow_forward_ios chevron.forward chevron.right
chevron_left chevron.backward chevron.left
chevron_right chevron.forward chevron.right
navigate_before chevron.backward chevron.left
navigate_next chevron.forward chevron.right
keyboard_arrow_left chevron.backward chevron.left
keyboard_arrow_right chevron.forward chevron.right
keyboard_arrow_down chevron.down
keyboard_arrow_up chevron.up
expand_more chevron.down
expand_less chevron.up
arrow_drop_down arrowtriangle.down.fill
arrow_drop_up arrowtriangle.up.fill
unfold_more chevron.up.chevron.down
unfold_less chevron.up.chevron.down
first_page arrow.backward.to.line arrow.left.to.line
last_page arrow.forward.to.line arrow.right.to.line
subdirectory_arrow_right arrow.turn.down.right
subdirectory_arrow_left arrow.turn.down.left
turn_right arrow.turn.up.right
turn_left arrow.turn.up.left
u_turn_left arrow.uturn.left
u_turn_right arrow.uturn.right
close xmark
clear xmark
cancel xmark.circle
highlight_off xmark.circle
check checkmark
done checkmark
done_outline checkmark
done_all checkmark.circle
check_circle checkmark.circle
task_alt checkmark.circle
task checkmark.circle
check_box checkmark.square
check_box_outline_blank square
indeterminate_check_box minus.square
radio_button_checked record.circle largecircle.fill.circle
radio_button_unchecked circle
toggle_on switch.2
toggle_off switch.2
add plus
add_circle plus.circle
control_point plus.circle
add_box plus.square
library_add plus.square.on.square
remove minus
remove_circle minus.circle
do_not_disturb_on minus.circle
delete trash
delete_forever trash
delete_sweep trash
edit pencil
create pencil
mode_edit pencil
edit_note square.and.pencil
edit_square square.and.pencil
rate_review square.and.pencil
drive_file_rename_outline pencil
border_color pencil.tip
ink_pen pencil.tip
stylus pencil.tip
edit_off pencil.slash
draw pencil.and.scribble scribble
gesture scribble
signature signature
save square.and.arrow.down
share square.and.arrow.up
ios_share square.and.arrow.up
send paperplane
schedule_send paperplane
search magnifyingglass
manage_search text.magnifyingglass
feature_search text.magnifyingglass
zoom_in plus.magnifyingglass
zoom_out minus.magnifyingglass
filter_list line.3.horizontal.decrease
filter_alt line.3.horizontal.decrease.circle
filter line.3.horizontal.decrease.circle
sort arrow.up.arrow.down
swap_vert arrow.up.arrow.down
import_export arrow.up.arrow.down
swap_horiz arrow.left.arrow.right
compare_arrows arrow.left.arrow.right
sync_alt arrow.left.arrow.right
partner_exchange arrow.left.arrow.right
tune slider.horizontal.3
settings gearshape
settings_suggest gearshape.2
miscellaneous_services gearshape.2
refresh arrow.clockwise
replay arrow.counterclockwise
restart_alt arrow.counterclockwise
sync arrow.triangle.2.circlepath
sync_saved_locally arrow.triangle.2.circlepath
autorenew arrow.triangle.2.circlepath
cached arrow.triangle.2.circlepath
loop arrow.triangle.2.circlepath
progress_activity arrow.triangle.2.circlepath
published_with_changes arrow.triangle.2.circlepath
undo arrow.uturn.backward arrow.uturn.left
redo arrow.uturn.forward arrow.uturn.right
reply arrowshape.turn.up.backward arrowshape.turn.up.left
reply_all arrowshape.turn.up.backward.2 arrowshape.turn.up.left.2
forward arrowshape.turn.up.forward arrowshape.turn.up.right
open_in_new arrow.up.forward.square arrow.up.right.square
launch arrow.up.forward.square arrow.up.right.square
outbound arrow.up.forward.circle arrow.up.right.circle
open_in_browser safari
link link
add_link link
insert_link link
link_off link
content_copy doc.on.doc
copy doc.on.doc
file_copy doc.on.doc
copy_all doc.on.doc
content_paste doc.on.clipboard
content_cut scissors
attach_file paperclip
attachment paperclip
download arrow.down.to.line
file_download arrow.down.to.line
upload arrow.up.to.line
file_upload arrow.up.to.line
upload_file doc.badge.arrow.up doc
cloud cloud
cloud_queue cloud
wb_cloudy cloud
cloud_upload icloud.and.arrow.up
cloud_download icloud.and.arrow.down
cloud_off icloud.slash
cloud_done checkmark.icloud
print printer
logout rectangle.portrait.and.arrow.forward rectangle.portrait.and.arrow.right
exit_to_app rectangle.portrait.and.arrow.forward rectangle.portrait.and.arrow.right
login person.crop.circle.badge.checkmark
power_settings_new power
mode_off_on power
power powerplug
lock lock
https lock
encrypted lock.shield
enhanced_encryption lock.shield
vpn_lock lock.shield
admin_panel_settings lock.shield
lock_open lock.open
no_encryption lock.slash
key key
vpn_key key
password key
passkey person.badge.key key
visibility eye
remove_red_eye eye
preview eye
visibility_off eye.slash
fingerprint touchid
face_unlock faceid
security checkmark.shield
gpp_good checkmark.shield
verified_user checkmark.shield
policy checkmark.shield
shield shield
gpp_bad xmark.shield
privacy_tip hand.raised
verified checkmark.seal
new_releases checkmark.seal
block nosign
do_not_disturb nosign
report exclamationmark.octagon
dangerous xmark.octagon
flag flag
outlined_flag flag
tour flag
assistant_photo flag
emoji_flags flag
sports_score flag.checkered flag
bookmark bookmark
bookmark_border bookmark
bookmarks bookmark
bookmark_add bookmark
bookmark_added bookmark.fill
bookmark_remove bookmark.slash
collections_bookmark books.vertical
favorite heart
favorite_border heart
heart_plus heart
heart_broken heart.slash
volunteer_activism heart.circle
star star
star_border star
grade star
star_rate star.fill
stars star.circle
star_half star.leadinghalf.filled star.lefthalf.fill
thumb_up hand.thumbsup
thumb_up_off_alt hand.thumbsup
thumb_up_alt hand.thumbsup
thumbs_up_down hand.thumbsup
thumb_down hand.thumbsdown
thumb_down_off_alt hand.thumbsdown
push_pin pin
keep pin
keep_public pin
keep_off pin.slash
label tag
label_important tag
new_label tag
sell tag
local_offer tag
loyalty tag
price_change tag
price_check tag
info info.circle
info_i info
help questionmark.circle
help_center questionmark.circle
question_mark questionmark
quiz questionmark.square
live_help questionmark.bubble
contact_support questionmark.bubble
error exclamationmark.circle
warning exclamationmark.triangle
warning_amber exclamationmark.triangle
report_problem exclamationmark.triangle
priority_high exclamationmark
feedback exclamationmark.bubble
sms_failed exclamationmark.bubble
notifications bell
notifications_none bell
notifications_active bell.badge
add_alert bell.badge
notification_important bell.badge
notifications_off bell.slash
notifications_paused bell.slash
circle_notifications bell.circle
mail envelope
email envelope
markunread envelope.badge
mark_email_unread envelope.badge
drafts envelope.open
mark_email_read envelope.open
contact_mail person.text.rectangle
alternate_email at
inbox tray
move_to_inbox tray.and.arrow.down
outbox tray.and.arrow.up
archive archivebox
unarchive arrow.up.bin
chat bubble.left
chat_bubble bubble.left
mark_chat_unread message.badge message
mark_unread_chat_alt message.badge message
comment text.bubble
insert_comment text.bubble
reviews text.bubble
comment_bank text.bubble
message message
sms message
textsms message
forum bubble.left.and.bubble.right
question_answer bubble.left.and.bubble.right
call phone
phone phone
local_phone phone
phone_in_talk phone.connection phone
call_end phone.down
phone_missed phone.down
phone_callback phone.arrow.down.left phone
phone_forwarded phone.arrow.up.right phone
call_made phone.arrow.up.right phone
call_received phone.arrow.down.left phone
video_call video
dialpad circle.grid.3x3
voicemail recordingtape
contacts person.crop.circle
contact_phone person.crop.circle
contact_page person.text.rectangle
person person
perm_identity person
account_circle person.crop.circle
person_pin person.crop.circle
account_box person.crop.square
supervised_user_circle person.2.circle
supervisor_account person.2.circle
people person.2
people_alt person.2
group person.2
users person.2
recent_actors person.2
handshake person.2
groups person.3
diversity_3 person.3
person_add person.badge.plus
person_add_alt person.badge.plus
group_add person.badge.plus
person_remove person.badge.minus
person_cancel person.crop.circle.badge.xmark
no_accounts person.crop.circle.badge.xmark
how_to_reg person.crop.circle.badge.checkmark
person_check person.crop.circle.badge.checkmark
person_search person.crop.circle.badge.questionmark
manage_accounts person.text.rectangle
person_edit person.text.rectangle
badge person.text.rectangle
assignment_ind person.text.rectangle
card_membership person.text.rectangle
record_voice_over person.wave.2 person
interpreter_mode person.wave.2 person
face face.smiling
mood face.smiling
sentiment_satisfied face.smiling
sentiment_satisfied_alt face.smiling
sentiment_very_satisfied face.smiling
sentiment_calm face.smiling
emoji_emotions face.smiling
insert_emoticon face.smiling
face_retouching_natural face.smiling
dermatology hand.raised
emoji_people figure.wave
child_care figure.and.child.holdinghands face.smiling
pediatrics figure.and.child.holdinghands face.smiling
family_restroom figure.2.and.child.holdinghands person.3
elderly figure.walk
accessible figure.roll accessibility
accessible_forward figure.roll accessibility
accessibility accessibility
accessibility_new accessibility
directions_run figure.run figure.walk
directions_walk figure.walk
hiking figure.hiking figure.walk
directions_bike bicycle
pedal_bike bicycle
two_wheeler bicycle
self_improvement figure.mind.and.body
fitness_center dumbbell
sports_gymnastics figure.gymnastics
pool figure.pool.swim
surfing figure.surfing
golf_course figure.golf
sports_soccer soccerball
sports_basketball basketball
sports_tennis tennis.racket
sports_football football
sports_baseball baseball
sports sportscourt
sports_esports gamecontroller
videogame_asset gamecontroller
gamepad gamecontroller
casino dice
extension puzzlepiece.extension puzzlepiece
schedule clock
access_time clock
query_builder clock
watch_later clock
pending clock
pending_actions clock
more_time clock
history clock.arrow.circlepath
restore clock.arrow.circlepath
manage_history clock.arrow.circlepath
update clock.arrow.2.circlepath arrow.clockwise
alarm alarm
alarm_on alarm
alarm_add alarm
timer timer
av_timer timer
timer_off timer
hourglass_empty hourglass
hourglass_top hourglass
hourglass_bottom hourglass
hourglass_full hourglass
timelapse timelapse
snooze zzz
bedtime moon.zzz
event calendar
event_note calendar
event_upcoming calendar
calendar_today calendar
calendar_month calendar
date_range calendar
today calendar
calendar_view_month calendar
calendar_view_week calendar
calendar_view_day calendar
perm_contact_calendar calendar
edit_calendar calendar.badge.plus calendar
event_available calendar.badge.checkmark calendar
event_busy calendar.badge.exclamationmark calendar
place mappin.and.ellipse
location_on mappin.and.ellipse
room mappin.and.ellipse
pin_drop mappin.and.ellipse
add_location mappin.and.ellipse
edit_location mappin.and.ellipse
not_listed_location mappin
wrong_location mappin.slash
location_off location.slash
my_location location
gps_fixed location
gps_not_fixed location
share_location location
near_me location
location_searching location.magnifyingglass location
navigation location.north
assistant_navigation location.north.circle
map map
route map
directions arrow.triangle.turn.up.right.diamond
assistant_direction arrow.triangle.turn.up.right.diamond
signpost signpost.right
follow_the_signs signpost.right
distance ruler
straighten ruler
architecture ruler
design_services pencil.and.ruler
explore safari
explore_off safari
compass_calibration safari
public globe
language globe
travel_explore globe
web globe
satellite_alt globe
translate character.bubble
g_translate character.bubble
flight airplane
airplanemode_active airplane
flight_takeoff airplane.departure
flight_land airplane.arrival
airplane_ticket ticket
local_activity ticket
confirmation_number ticket
luggage suitcase
directions_car car
local_taxi car
commute car
car_rental car
ev_station bolt.car car
local_gas_station fuelpump
local_parking parkingsign
directions_bus bus
train tram
tram tram
subway tram
directions_boat ferry
sailing sailboat
local_shipping truck.box shippingbox
delivery_dining scooter
moped scooter
inventory shippingbox
inventory_2 shippingbox
package_2 shippingbox
orders shippingbox
local_hospital cross.case
medical_services cross.case
medical_information cross.case
dentistry cross.case
health_and_safety heart.text.square
cardiology heart.text.square
monitor_heart waveform.path.ecg
emergency staroflife
local_pharmacy pills
medication pills
medication_liquid pills
prescriptions pills
vaccines syringe
healing bandage
bloodtype drop
stethoscope stethoscope
psychology brain.head.profile
neurology brain.head.profile
psychology_alt brain
science testtube.2
biotech testtube.2
lab_profile testtube.2
experiment testtube.2
clinical_notes doc.text
local_grocery_store cart
shopping_cart cart
shopping_cart_checkout cart
add_shopping_cart cart.badge.plus
remove_shopping_cart cart.badge.minus
shopping_bag bag
local_mall bag
shopping_basket basket
grocery basket
store storefront building.2
storefront storefront building.2
restaurant fork.knife
restaurant_menu fork.knife
local_dining fork.knife
fastfood fork.knife
lunch_dining fork.knife
dinner_dining fork.knife
ramen_dining fork.knife
local_pizza fork.knife
set_meal fork.knife
skillet frying.pan fork.knife
nutrition carrot leaf
local_cafe cup.and.saucer
coffee cup.and.saucer
free_breakfast cup.and.saucer
emoji_food_beverage cup.and.saucer
local_bar wineglass
liquor wineglass
cake birthday.cake gift
celebration party.popper sparkles
card_giftcard gift
redeem gift
hotel bed.double
bed bed.double
weekend sofa
chair chair
kitchen refrigerator
business building.2
apartment building.2
domain building.2
location_city building.2
home_work building.2
account_balance building.columns
school graduationcap
class book.closed
work briefcase
business_center briefcase
payment creditcard
payments creditcard
credit_card creditcard
credit_score creditcard
point_of_sale creditcard
local_atm banknote
money banknote
savings banknote
account_balance_wallet wallet.pass creditcard
wallet wallet.pass creditcard
attach_money dollarsign
paid dollarsign.circle
monetization_on dollarsign.circle
currency_exchange dollarsign.arrow.circlepath arrow.triangle.2.circlepath
euro eurosign
euro_symbol eurosign
percent percent
discount percent
calculate plus.forwardslash.minus
functions function
receipt doc.text
receipt_long doc.text
request_quote doc.text
request_page doc.text
description doc.text
article doc.text
summarize doc.text
contract doc.text
assignment doc.text
source doc.text
text_snippet doc.plaintext
note note.text
sticky_note_2 note.text
note_stack note.text
note_add doc.badge.plus
note_stack_add doc.badge.plus
post_add doc.badge.plus
insert_drive_file doc
draft doc
file_present doc
picture_as_pdf doc.richtext
folder folder
folder_open folder
topic folder
snippet_folder folder
drive_file_move folder
create_new_folder folder.badge.plus
folder_shared folder.badge.person.crop
checklist checklist
rule checklist
fact_check checklist
grading checklist
assignment_turned_in checklist
playlist_add text.badge.plus
playlist_add_check text.badge.checkmark
list list.bullet
format_list_bulleted list.bullet
format_list_numbered list.number
toc list.bullet
notes text.alignleft
subject text.alignleft
short_text text.alignleft
wrap_text text.alignleft
read_more text.alignleft
format_align_left text.alignleft
format_align_center text.aligncenter
format_align_right text.alignright
format_align_justify text.justify
view_headline text.justify
format_quote text.quote
format_bold bold
format_italic italic
format_underlined underline
strikethrough_s strikethrough
text_fields textformat
title textformat
text_format textformat
font_download textformat
format_size textformat.size
spellcheck textformat.abc
abc textformat.abc
superscript textformat.superscript
subscript textformat.subscript
book book
book_2 book
book_5 book
menu_book book
auto_stories book
import_contacts book
chrome_reader_mode book
book_online book
local_library books.vertical
library_books books.vertical
history_edu pencil
newspaper newspaper
news newspaper
feed newspaper
rss_feed antenna.radiowaves.left.and.right
dynamic_feed square.stack
campaign megaphone
announcement megaphone
code chevron.left.forwardslash.chevron.right
integration_instructions chevron.left.forwardslash.chevron.right
html chevron.left.forwardslash.chevron.right
data_object curlybraces
api curlybraces
javascript curlybraces
terminal terminal
bug_report ladybug
pest_control ant
build wrench.and.screwdriver
engineering wrench.and.screwdriver
home_repair_service wrench.and.screwdriver
build_circle wrench.and.screwdriver
construction hammer
handyman hammer
hardware hammer
carpenter hammer
developer_mode hammer
plumbing wrench wrench.and.screwdriver
electrical_services bolt
image photo
photo photo
insert_photo photo
wallpaper photo
broken_image photo
image_not_supported photo
hide_image photo
photo_size_select_actual photo
gif photo
landscape mountain.2
terrain mountain.2
photo_library photo.on.rectangle
collections photo.on.rectangle
perm_media photo.on.rectangle
photo_camera camera
camera_alt camera
camera camera
photo_camera_front camera
camera_front camera
add_a_photo camera
add_photo_alternate photo.badge.plus photo
cameraswitch arrow.triangle.2.circlepath.camera
flip_camera_ios arrow.triangle.2.circlepath.camera
photo_filter camera.filters
filter_vintage camera.filters
crop crop
crop_rotate crop.rotate
rotate_left rotate.left
rotate_right rotate.right
aspect_ratio aspectratio
panorama pano
burst_mode square.stack
center_focus_strong viewfinder
filter_center_focus viewfinder
crop_free viewfinder
qr_code_scanner qrcode.viewfinder
document_scanner doc.viewfinder
qr_code qrcode
qr_code_2 qrcode
barcode barcode qrcode
videocam video
videocam_off video.slash
video_library play.rectangle.on.rectangle
video_replies play.rectangle.on.rectangle
subscriptions play.rectangle.on.rectangle
slideshow play.rectangle
movie film
movie_creation film
local_movies film
theaters theatermasks
theater_comedy theatermasks
live_tv tv
tv tv
play_arrow play.fill
play_circle play.circle
pause pause.fill
pause_circle pause.circle
stop stop.fill
stop_circle stop.circle
skip_next forward.end.fill
skip_previous backward.end.fill
fast_forward forward.fill
fast_rewind backward.fill
shuffle shuffle
repeat repeat
fiber_manual_record circle.fill
mic mic
mic_none mic
mic_off mic.slash
music_note music.note
audiotrack music.note
library_music music.note.list
queue_music music.note.list
playlist_play music.note.list
piano pianokeys
headphones headphones
headset headphones
headset_mic headphones
support_agent headphones
earbuds earbuds
hearing ear
volume_up speaker.wave.2
volume_down speaker.wave.1
volume_mute speaker
volume_off speaker.slash
speaker hifispeaker
radio radio
podcasts dot.radiowaves.left.and.right
palette paintpalette
color_lens paintpalette
brush paintbrush
format_paint paintbrush
format_color_fill paintbrush
opacity drop.halffull
invert_colors drop
water_drop drop
contrast circle.lefthalf.filled
brightness_6 circle.lefthalf.filled
brightness_medium circle.lefthalf.filled
highlight highlighter
auto_awesome sparkles
auto_awesome_motion sparkles
cleaning_services sparkles
auto_fix_high wand.and.stars
auto_fix_normal wand.and.stars
lightbulb lightbulb
tips_and_updates lightbulb
emoji_objects lightbulb
light lightbulb
bolt bolt
flash_on bolt
electric_bolt bolt
flash_off bolt.slash
whatshot flame
local_fire_department flame
fire_extinguisher flame
wb_sunny sun.max
light_mode sun.max
sunny sun.max
flare sun.max
brightness_high sun.max
brightness_low sun.min
partly_cloudy_day cloud.sun
rainy cloud.rain
umbrella umbrella
beach_access beach.umbrella umbrella
ac_unit snowflake
thermostat thermometer
air wind
dark_mode moon
mode_night moon
nightlight moon
eco leaf
spa leaf
local_florist leaf
park tree leaf
forest tree leaf
pets pawprint
recycling arrow.3.trianglepath
emoji_events trophy rosette
military_tech medal rosette
workspace_premium rosette
wifi wifi
wifi_off wifi.slash
signal_cellular_alt cellularbars
bluetooth antenna.radiowaves.left.and.right
nfc wave.3.right
contactless wave.3.right
sensors dot.radiowaves.left.and.right
radar dot.radiowaves.left.and.right
battery_full battery.100
battery_std battery.100
battery_alert battery.25
battery_unknown battery.50 battery.25
smartphone iphone
phone_android iphone
phone_iphone iphone
stay_current_portrait iphone
send_to_mobile iphone
mobile_friendly iphone
mobile_off iphone.slash
phonelink_lock lock.iphone
screen_lock_portrait lock.iphone
tablet ipad
tablet_mac ipad
laptop laptopcomputer
computer laptopcomputer
desktop_windows desktopcomputer
desktop_mac desktopcomputer
monitor display
devices laptopcomputer.and.iphone
devices_other laptopcomputer.and.iphone
phonelink laptopcomputer.and.iphone
watch applewatch
keyboard keyboard
keyboard_hide keyboard.chevron.compact.down
keyboard_return return
keyboard_tab arrow.right.to.line
backspace delete.backward
keyboard_backspace delete.backward
space_bar space
keyboard_command_key command
keyboard_option_key option
keyboard_capslock capslock
mouse computermouse
storage externaldrive
dns server.rack
memory memorychip
router wifi.router wifi
cast airplayvideo
airplay airplayvideo
cast_connected airplayvideo
screen_share rectangle.on.rectangle
picture_in_picture pip
splitscreen rectangle.split.1x2
web_asset macwindow
tab square.on.square
fullscreen arrow.up.left.and.arrow.down.right
open_in_full arrow.up.left.and.arrow.down.right
fullscreen_exit arrow.down.right.and.arrow.up.left
close_fullscreen arrow.down.right.and.arrow.up.left
open_with arrow.up.and.down.and.arrow.left.and.right
pan_tool hand.raised
back_hand hand.raised
front_hand hand.raised
waving_hand hand.wave hand.raised
touch_app hand.tap hand.point.up
swipe hand.draw
pinch hand.pinch
bar_chart chart.bar
insert_chart chart.bar
leaderboard chart.bar
analytics chart.bar
poll chart.bar
assessment chart.bar.doc.horizontal chart.bar
pie_chart chart.pie
donut_large chart.pie
data_usage chart.pie
show_chart chart.line.uptrend.xyaxis
timeline chart.line.uptrend.xyaxis
multiline_chart chart.line.uptrend.xyaxis
trending_up chart.line.uptrend.xyaxis
insights chart.line.uptrend.xyaxis
query_stats chart.line.uptrend.xyaxis
area_chart chart.line.uptrend.xyaxis
trending_down chart.line.downtrend.xyaxis
trending_flat arrow.forward arrow.right
scatter_plot chart.dots.scatter
speed gauge speedometer
tag number
numbers number
emoji_symbols number
account_tree arrow.triangle.branch
call_split arrow.triangle.branch
alt_route arrow.triangle.branch
fork_right arrow.triangle.branch
merge_type arrow.triangle.merge
merge arrow.triangle.merge
call_merge arrow.triangle.merge
hub point.3.connected.trianglepath.dotted
device_hub point.3.connected.trianglepath.dotted
layers square.3.layers.3d square.stack
stacks square.stack.3d.up square.stack
token circle.hexagongrid
circle circle
lens circle.fill
square square
crop_square square
change_history triangle
select_all selection.pin.in.out
highlight_alt selection.pin.in.out
deselect xmark.square
low_priority arrow.down.to.line
vertical_align_top arrow.up.to.line
vertical_align_bottom arrow.down.to.line
height arrow.up.and.down
expand arrow.up.and.down
next_plan arrow.forward.circle arrow.right.circle
"""
}
