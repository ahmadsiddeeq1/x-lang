app quiz
  targets api admin
  db sqlite
  locale ar
  region IQ
  timezone Asia/Baghdad
  rate api 120/min
  rate auth 10/min ip, 5/min phone.as_phone ?? ip
  rate ai 15/min

auth
  user User
  login phone password
  token config.token_days
  active is_active
  admin role == admin
