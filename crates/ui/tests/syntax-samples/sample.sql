-- Track customer orders and summarize paid revenue.
CREATE TABLE IF NOT EXISTS customers (
  id INTEGER PRIMARY KEY,
  email TEXT NOT NULL UNIQUE,
  active BOOLEAN NOT NULL DEFAULT TRUE
);

CREATE TABLE IF NOT EXISTS orders (
  id INTEGER PRIMARY KEY,
  customer_id INTEGER NOT NULL REFERENCES customers(id),
  amount DECIMAL(10, 2) NOT NULL CHECK (amount >= 0),
  status TEXT NOT NULL DEFAULT 'pending'
);

CREATE INDEX IF NOT EXISTS orders_customer_status
  ON orders (customer_id, status);

INSERT INTO customers (id, email) VALUES
  (1, 'o''connor@example.com'),
  (2, 'sample@example.com');

INSERT INTO orders (id, customer_id, amount, status) VALUES
  (1, 1, 24.50, 'paid'),
  (2, 1, 10.00, 'pending'),
  (3, 2, 7.25, 'paid');

/* Include active customers with no paid orders.
    A missing total is displayed as zero. */
WITH paid_totals AS (
  SELECT customer_id, SUM(amount) AS revenue, COUNT(*) AS order_count
  FROM orders
  WHERE status = 'paid'
  GROUP BY customer_id
)
SELECT c.email,
       COALESCE(t.revenue, 0) AS revenue,
       CASE WHEN t.order_count IS NULL THEN 'new' ELSE 'returning' END AS segment
FROM customers AS c
LEFT JOIN paid_totals AS t ON c.id = t.customer_id
WHERE c.active = TRUE
ORDER BY revenue DESC
LIMIT 10;
