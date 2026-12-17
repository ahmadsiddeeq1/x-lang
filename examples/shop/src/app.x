app shop
  targets api web android
  db sqlite

auth
  user User
  login email password
  token 30d
  admin role == admin

model User
  name text 2..60 "الاسم"
  email email unique
  password password
  role customer|admin = customer
  orders [Order]
  out id name email

model Product
  name text ..100 "الاسم"
  price num 0.. "السعر"
  stock int = 0
  photo image?
  out id name price stock photo.url

model Order owner user
  user User
  items [OrderItem]
  status pending|paid|shipped = pending
  receipt file?
  total = items.sum(price * qty)
  out id status total items{product qty price} receipt.url created_at

model OrderItem
  order Order
  product Product
  qty int 1..
  price num

type CartLine
  product Product
  qty int 1..

api /api
  get products(search text ..50?) public
    Product.where(name.contains(search) if search).order(name).page
  post products(name text ..100, price num 0.., stock int = 0, photo image 2MB?) admin
    return Product.create(name, price, stock, photo) status 201
  put products/:product(name text ..100, price num 0.., stock int = 0, photo image 2MB?) admin
    product.update(name, price, stock, photo: photo ?? product.photo)
  delete products/:product admin
    product.delete
  post orders/:order/receipt(receipt file 5MB pdf jpg png)
    order.update(receipt)
  post orders(items [CartLine] ..20)
    o = transaction
      o = Order.create(user: me)
      for l in items
        check l.product.stock >= l.qty else fail out_of_stock 409 {product_id: l.product.id}
        OrderItem.create(order: o, product: l.product, qty: l.qty, price: l.product.price)
        l.product.dec(stock, l.qty)
      o
    return o status 201 msg order_placed

admin /admin
  group "المتجر"
    Product "منتج" "المنتجات"
      form
        name
        price
        stock
        photo max 2MB
      table
        photo circular
        name search sort
        price sort
        stock sort

screen Products route "/"
  state search = ""
  items = paged get products(search)
  col
    input search hint "ابحث"
    list items as p expand
      empty shopping_bag "لا توجد منتجات"
      row pad 12 -> go "/product/{p.id}"
        image p.photo_url size(56)
        col expand
          text p.name bold
          text "{p.price} د.ع" muted
