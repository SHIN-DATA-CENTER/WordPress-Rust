-- Synthetic WordPress 7.2 Multisite rows. Names and content are local test fixtures.
INSERT INTO lab_blogs VALUES
 (1,1,'network.example.test','/','2021-02-03 12:00:00','2022-02-03 12:00:00',1,0,0,0,0,0),
 (3,1,'network.example.test','/garden/','2021-02-03 12:00:00','2022-02-03 12:00:00',1,0,0,0,0,0),
 (9,1,'network.example.test','/old/','2021-02-03 12:00:00','2022-02-03 12:00:00',1,1,0,0,0,0);
INSERT INTO lab_users VALUES
 (2,'main-only','not-a-password','owner','not-a-person@example.test','','2000-01-01 01:00:00','unused',0,'Only main',0,0),
 (11,'green','discard-global','garden-writer','no-mail@example.test','','2000-01-01 01:00:00','unused',0,'Garden author',0,0),
 (22,'never-selected','not-for-import','hidden','not-an-account@example.test','','2000-01-01 01:00:00','unused',0,'Not selected',1,1);
INSERT INTO lab_users (display_name,spam,deleted,user_login,ID) VALUES ('Garden reader',0,0,'visitor',12);
INSERT INTO lab_usermeta (user_id,meta_key,meta_value) VALUES (11,'lab_3_capabilities','not for import');
INSERT INTO lab_3_users (ID,user_login,display_name,spam,deleted) VALUES (11,'wrong-table','Not shared',0,0);
INSERT INTO lab_options (option_name,option_value) VALUES ('home','https://network.example.test'),('siteurl','https://network.example.test/'),('permalink_structure','/%postname%/');
INSERT INTO lab_3_options (option_name,option_value) VALUES
 ('home','https://network.example.test/garden/'),('siteurl','https://network.example.test/garden'),
 ('blogname','Garden journal'),('timezone_string','Asia/Tokyo'),('blog_public','1'),('permalink_structure','/%postname%/');
INSERT INTO lab_9_options (option_name,option_value) VALUES ('home','https://network.example.test/old'),('siteurl','https://network.example.test/old');
INSERT INTO lab_posts (ID,post_author,post_name,post_type,post_status,post_password,post_date_gmt,post_title,post_content) VALUES
 (5,2,'notice','post','publish','','2024-01-02 03:00:00','Root notice','Root content only');
INSERT INTO lab_3_posts (ID,post_author,post_name,post_type,post_status,post_password,post_date_gmt,post_modified_gmt,post_title,post_content) VALUES
 (5,11,'notice','post','publish','','2024-01-02 03:00:00','2024-01-02 05:00:00','Garden notice','<p>Garden news</p>'),
 (8,11,'seeds','post','private','','2024-01-03 10:00:00','2024-01-03 12:00:00','Inventory','Private inventory');
INSERT INTO lab_3_comments (comment_ID,comment_post_ID,comment_author,comment_content,comment_approved,comment_date_gmt,user_id) VALUES
 (15,5,'Garden reader','I read this',1,'2024-01-11 03:00:00',12);
INSERT INTO lab_9_posts (ID,post_author,post_name,post_type,post_status,post_password,post_date_gmt,post_title,post_content) VALUES
 (5,22,'notice','post','publish','','2024-01-02 04:00:00','Archived notice','Archived journal');
