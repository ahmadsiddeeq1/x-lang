test "products are listed, sorted and searched"
  Product.create(name: "Tea", price: 2.5, stock: 10)
  Product.create(name: "Coffee", price: 4, stock: 5)
  r = get products()
  expect r.success
  expect r.data.count == 2
  expect r.data[0].name == "Coffee"
  expect r.meta.pagination.total == 2
  r = get products(search: "te")
  expect r.data.count == 1
  expect r.data[0].name == "Tea"

test "an order needs a signed-in user"
  r = post orders(items: [])
  expect r.status == 401
  expect r.code == unauthenticated

test "placing an order takes the stock"
  u = User.create(name: "Ali", email: "ali@example.com", password: "secret123")
  p = Product.create(name: "Tea", price: 2.5, stock: 10)
  me = u
  r = post orders(items: [{product: p, qty: 3}])
  expect r.status == 201
  expect r.message == "Order placed"
  expect r.data.total == 7.5
  expect r.data.status == "pending"
  expect r.data.items[0].product.name == "Tea"
  p.refresh
  expect p.stock == 7
  expect Order.count == 1
  expect u.orders.count == 1

test "out of stock fails and keeps the stock"
  u = User.create(name: "Ali", email: "ali@example.com", password: "secret123")
  p = Product.create(name: "Tea", price: 2.5, stock: 1)
  me = u
  r = post orders(items: [{product: p, qty: 3}])
  expect r.status == 409
  expect r.code == out_of_stock
  expect r.data.product_id == p.id
  expect Order.count == 0
  p.refresh
  expect p.stock == 1

test "validation lists every bad field"
  me = User.create(name: "Ali", email: "ali@example.com", password: "secret123")
  r = post orders(items: [{product: 999, qty: 0}])
  expect r.status == 422
  expect r.code == validation_failed
  expect r.errors["items.0.product"] != null
  expect r.errors["items.0.qty"] != null

test "an admin adds a product with a photo"
  me = User.create(name: "Sara", email: "sara@example.com", password: "secret123", role: admin)
  r = post products(name: "Tea", price: 2.5, photo: upload("tea.png"))
  expect r.status == 201
  expect r.data.photo_url.starts("/files/public/")
  expect r.data.photo_url.contains(".png")
  p = Product.first
  expect p.photo.name == "tea.png"
  expect p.photo.mime == "image/png"
  r = put products/{p.id}(name: "Green tea", price: 3)
  expect r.data.name == "Green tea"
  expect r.data.photo_url == p.photo.url

test "a photo must be a small image"
  me = User.create(name: "Sara", email: "sara@example.com", password: "secret123", role: admin)
  r = post products(name: "Tea", price: 2.5, photo: upload("notes.txt"))
  expect r.status == 422
  expect r.errors.photo != null
  r = post products(name: "Tea", price: 2.5, photo: upload("big.jpg", size: 3MB))
  expect r.status == 422
  expect r.errors.photo[0].contains("2 MB")
  r = post products(name: "Tea", price: 2.5, photo: "not a file")
  expect r.status == 422
  expect Product.count == 0

test "customers can't add products"
  me = User.create(name: "Ali", email: "ali@example.com", password: "secret123")
  r = post products(name: "Tea", price: 2.5)
  expect r.status == 403

test "a receipt is private and its link is signed"
  u = User.create(name: "Ali", email: "ali@example.com", password: "secret123")
  o = Order.create(user: u)
  me = u
  r = post orders/{o.id}/receipt(receipt: upload("paid.pdf"))
  expect r.success
  expect r.data.receipt_url.starts("/files/private/")
  expect r.data.receipt_url.contains("sig=")
  r = post orders/{o.id}/receipt(receipt: upload("paid.docx"))
  expect r.status == 422
  o.refresh
  expect o.receipt.name == "paid.pdf"
