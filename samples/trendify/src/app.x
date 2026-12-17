# Not counted: the parts of Trendify's app setup and config that the comment slice uses.
# The Laravel and Flutter sides leave their providers and config out too.
app trendify
  targets api android ios
  db mysql
  colors brand #FF2D55, brand_deep #C2003A, thunder #FFB300
  rate comments 10/min
  rate reactions 60/min

config
  comment_max = 500
