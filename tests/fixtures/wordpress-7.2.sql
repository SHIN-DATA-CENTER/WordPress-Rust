-- Manufactured example only. No user database or actual credentials.
SET NAMES utf8mb4;
/*!40000 ALTER TABLE `lab_posts` DISABLE KEYS */;
INSERT INTO `lab_options` (`option_id`, `option_name`, `option_value`, `autoload`) VALUES
(1,'home','https://old.example.test/','yes'),
(2,'siteurl','https://old.example.test/cms','yes'),
(3,'blogname','テスト移行 & Notes','yes'),
(4,'permalink_structure','/%year%/%postname%/','yes'),
(5,'default_category','12','yes'),
(6,'page_on_front','2','yes'),
(7,'show_on_front','page','yes'),
(8,'posts_per_page','23','yes'),
(12,'posts_per_rss','5','yes'),
(13,'rss_use_excerpt','1','yes'),
(9,'users_can_register','1','yes'),
(10,'sticky_posts','a:1:{i:0;i:4;}','yes'),
(11,'admin_email','ignored@example.test','yes');
INSERT INTO `lab_users` VALUES (22,'author','ignored-placeholder','former','author@example.test','','2026-01-01 00:00:00','ignored-key',0,'Original Author');
INSERT INTO `lab_usermeta` VALUES (1,22,'lab_capabilities','not imported');
INSERT INTO `lab_terms` VALUES (11,'Culture','culture',0),(12,'Books','books',0),(13,'Review','review',0);
INSERT INTO `lab_term_taxonomy` VALUES (31,11,'category','',0,0),(32,12,'category','Reading',11,1),(33,13,'post_tag','',0,1);
INSERT INTO `lab_term_relationships` VALUES (4,32,0),(4,33,0);
INSERT INTO `lab_termmeta` VALUES (1,12,'colour','teal');
INSERT INTO `lab_posts` (ID,post_author,post_date_gmt,post_content,post_title,post_status,post_password,post_name,post_modified_gmt,post_parent,guid,post_type,comment_status) VALUES
(1,22,'2026-11-20 07:00:00','<!-- wp:paragraph --><p>Imported pattern</p><!-- /wp:paragraph -->','Pattern','publish','','native-pattern','2026-11-21 07:00:00',0,'https://old.example.test/?p=1','wp_block','closed'),
(2,22,'2026-11-20 07:00:00','<!-- wp:block {"ref":1} /--><!-- wp:latest-posts {"categories":[{"id":12}]} /-->','Start','publish','','home','2026-11-21 07:00:00',0,'https://old.example.test/?page_id=2','page','closed'),
(3,22,'2026-11-20 07:00:00','<p>Hidden text</p>','Protected story','publish','dummy-only','protected','2026-11-21 07:00:00',0,'https://old.example.test/?p=3','post','closed'),
(4,22,'2026-11-20 07:00:00','<p>Alice''s bookshelf.</p>\n<img src="https://old.example.test/wp-content/uploads/2026/11/cover.png">','本棚','publish','','bookshelf','2026-11-21 07:00:00',0,'https://old.example.test/?p=4','post','open'),
(5,22,'2026-11-20 07:00:00','<!-- wp:block {"ref":1} /-->','Earlier chapter','inherit','','4-revision-v1','2026-11-21 07:00:00',4,'https://old.example.test/?p=5','revision','closed'),
(6,22,'2026-11-20 07:00:00','','Cover','inherit','','cover','2026-11-21 07:00:00',4,'https://old.example.test/wp-content/uploads/2026/11/cover.png','attachment','closed'),
(7,22,'2026-11-20 07:00:00','','Not a post','auto-draft','','','2026-11-21 07:00:00',0,'https://old.example.test/?p=7','post','closed');
INSERT INTO lab_postmeta VALUES(1,4,'_thumbnail_id','6'),(2,6,'_wp_attached_file','2026/11/cover.png'),(3,6,'_wp_attachment_image_alt','Paper cover');
INSERT INTO lab_comments VALUES (50,4,'Guest','guest@example.test','','','2026-11-24 00:00:00','2026-11-24 00:00:00','Loved it!',0,'1','','comment',0,0),(51,4,'Writer','author@example.test','','','2026-11-25 00:00:00','2026-11-25 00:00:00','Thanks!',0,'1','','comment',50,22);
INSERT INTO lab_commentmeta VALUES (1,50,'sample','value');
INSERT INTO lab_plugin_data VALUES(1,'Ignored by design; including semicolons.');
/*!40000 ALTER TABLE `lab_posts` ENABLE KEYS */;
