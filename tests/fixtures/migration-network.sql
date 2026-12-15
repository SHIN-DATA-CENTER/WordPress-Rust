-- Synthetic data for tests/migration-acceptance.mjs. No site connection.
INSERT INTO wp_options(option_name, option_value) VALUES
('home','https://origin.example.test'),('timezone_string','Asia/Tokyo'),
('blogname','Tokyo Journal'),
('permalink_structure','/%year%/%monthnum%/%day%/%postname%/');
INSERT INTO wp_posts(ID,post_type,post_status,post_password,post_name,post_title,post_content,post_date,post_date_gmt,post_parent) VALUES
(1,'post','publish','','midnight','Midnight','<a href="https://origin.example.test/?page_id=5">Visit</a>','2025-01-01 00:00:00','0000-00-00 00:00:00',0),
(5,'page','publish','','north','North','<p>CHILD-CHECK</p>','2025-01-01 09:00:00','2025-01-01 00:00:00',6),
(6,'page','publish','','map','Map','<p>PARENT-CHECK</p>','2025-01-01 07:00:00','2024-12-31 22:00:00',0),
(7,'post','publish','fixture-only','hidden','Hidden','<p>PRIVATE-CHECK</p>','2025-01-01 12:00:00','2025-01-01 03:00:00',0),
(8,'post','future','','scheduled','Scheduled','<p>FUTURE-CHECK</p>','2099-01-01 00:00:00','0000-00-00 00:00:00',0),
(9,'post','future','','undated','Undated','<p>UNDATED-CHECK</p>','0000-00-00 00:00:00','0000-00-00 00:00:00',0);
