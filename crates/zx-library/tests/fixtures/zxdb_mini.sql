-- --------------------------------------------------------
-- Handmade test fixture in the format of ZXDB_mysql.sql.
-- Every title, label and file in it is invented.
-- --------------------------------------------------------

/*!40101 SET @OLD_CHARACTER_SET_CLIENT=@@CHARACTER_SET_CLIENT */;
/*!50503 SET NAMES utf8mb4 */;
CREATE DATABASE IF NOT EXISTS `zxdb` /*!40100 DEFAULT CHARACTER SET utf8 COLLATE utf8_bin */;
USE `zxdb`;

-- Dumping structure for table zxdb.aliases
CREATE TABLE IF NOT EXISTS `aliases` (
  `entry_id` int(11) DEFAULT NULL,
  `release_seq` int(11) DEFAULT NULL,
  `language_id` int(11) DEFAULT NULL,
  `title` int(11) DEFAULT NULL,
  PRIMARY KEY (`entry_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.aliases: ~3 rows (approximately)
/*!40000 ALTER TABLE `aliases` DISABLE KEYS */;
INSERT INTO `aliases` (`entry_id`, `release_seq`, `language_id`, `title`) VALUES
	(1001, 1, 'en', 'Zorblax'),
	(1001, 0, 'es', 'La Venganza de Zorblax'),
	(1003, 0, 'en', 'Ixx Caverns');
/*!40000 ALTER TABLE `aliases` ENABLE KEYS */;

-- Dumping structure for table zxdb.authors
CREATE TABLE IF NOT EXISTS `authors` (
  `entry_id` int(11) DEFAULT NULL,
  `label_id` int(11) DEFAULT NULL,
  `team_id` int(11) DEFAULT NULL,
  `author_seq` int(11) DEFAULT NULL,
  PRIMARY KEY (`entry_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.authors: ~4 rows (approximately)
/*!40000 ALTER TABLE `authors` DISABLE KEYS */;
INSERT INTO `authors` (`entry_id`, `label_id`, `team_id`, `author_seq`) VALUES
	(1001, 602, NULL, 2),
	(1001, 601, NULL, 1),
	(1005, 603, NULL, 1),
	(1007, 603, NULL, 1);
/*!40000 ALTER TABLE `authors` ENABLE KEYS */;

-- Dumping structure for table zxdb.availabletypes
CREATE TABLE IF NOT EXISTS `availabletypes` (
  `id` int(11) DEFAULT NULL,
  `text` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.availabletypes: ~9 rows (approximately)
/*!40000 ALTER TABLE `availabletypes` DISABLE KEYS */;
INSERT INTO `availabletypes` (`id`, `text`) VALUES
	('*', '** DUPLICATED **'),
	('A', 'Available'),
	('D', 'Distribution denied'),
	('S', 'Distribution denied - still for sale'),
	('?', 'MIA'),
	('N', 'Never released'),
	('R', 'Never released - recovered'),
	('T', 'Not Typed In'),
	('X', 'Not archived (available elsewhere)');
/*!40000 ALTER TABLE `availabletypes` ENABLE KEYS */;

-- Dumping structure for table zxdb.downloads
CREATE TABLE IF NOT EXISTS `downloads` (
  `id` int(11) DEFAULT NULL,
  `entry_id` int(11) DEFAULT NULL,
  `release_seq` int(11) DEFAULT NULL,
  `file_link` int(11) DEFAULT NULL,
  `file_date` int(11) DEFAULT NULL,
  `file_size` int(11) DEFAULT NULL,
  `file_md5` int(11) DEFAULT NULL,
  `filetype_id` int(11) DEFAULT NULL,
  `scr_border` int(11) DEFAULT NULL,
  `language_id` int(11) DEFAULT NULL,
  `is_demo` int(11) DEFAULT NULL,
  `schemetype_id` int(11) DEFAULT NULL,
  `machinetype_id` int(11) DEFAULT NULL,
  `file_code` int(11) DEFAULT NULL,
  `file_barcode` int(11) DEFAULT NULL,
  `file_dl` int(11) DEFAULT NULL,
  `casetype_id` int(11) DEFAULT NULL,
  `sourcetype_id` int(11) DEFAULT NULL,
  `release_year` int(11) DEFAULT NULL,
  `comments` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.downloads: ~18 rows (approximately)
/*!40000 ALTER TABLE `downloads` DISABLE KEYS */;
INSERT INTO `downloads` (`id`, `entry_id`, `release_seq`, `file_link`, `file_date`, `file_size`, `file_md5`, `filetype_id`, `scr_border`, `language_id`, `is_demo`, `schemetype_id`, `machinetype_id`, `file_code`, `file_barcode`, `file_dl`, `casetype_id`, `sourcetype_id`, `release_year`, `comments`) VALUES
	(5001, 1001, 0, '/pub/sinclair/games/z/ZorblaxsRevenge.tzx.zip', 'Jan 01 2001', 12345, NULL, 8, 7, 'en', 0, 'S7', 3, NULL, NULL, NULL, NULL, 'O', 1985, NULL),
	(5002, 1001, 1, '/pub/sinclair/games/z/ZorblaxsRevenge(BudgetBlasters).tap.zip', 'Jan 01 2001', 11111, NULL, 8, 7, 'en', 0, '--', 3, NULL, NULL, NULL, NULL, 'R', 1987, 'Budget re-release, \'side A\' only'),
	(5003, 1001, 0, '/pub/sinclair/screens/load/z/scr/ZorblaxsRevenge.scr', NULL, 6912, NULL, 1, 7, NULL, 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(5004, 1001, 0, '/pub/sinclair/screens/in-game/z/ZorblaxsRevenge.gif', NULL, 4000, NULL, 2, 7, NULL, 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(5005, 1001, 0, '/zxdb/sinclair/pokes/z/Zorblax\'s Revenge (1985)(Quantum Pixel).pok', NULL, 80, NULL, 74, 7, NULL, 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(5006, 1001, 0, '/pub/sinclair/games-info/z/ZorblaxsRevenge.txt', NULL, 2048, NULL, 28, 7, 'en', 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(5007, 1001, 0, 'https://example.org/zorblax/making-of.html', NULL, NULL, NULL, 0, 7, NULL, 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(5008, 1002, 0, '/pub/sinclair/games/b/Blorb.tzx.zip', NULL, 9000, NULL, 8, 7, NULL, 0, '++', 5, NULL, NULL, NULL, NULL, 'O', 1986, NULL),
	(5009, 1003, 0, '/pub/sinclair/games/c/CrystalCavernsOfIxx.dsk.zip', NULL, 70000, NULL, 11, 7, NULL, 0, NULL, 8, NULL, NULL, NULL, NULL, 'O', 1988, NULL),
	(5010, 1005, 0, '/pub/sinclair/utils/s/SpreadsheetWizard.tap.zip', NULL, 5000, NULL, 8, 7, NULL, 0, NULL, 3, NULL, NULL, NULL, NULL, NULL, 1984, NULL),
	(5011, 1007, 0, '/pub/sinclair/games/z/ZorblaxRemix.z80.zip', NULL, 30000, NULL, 10, 7, NULL, 0, NULL, 4, NULL, NULL, NULL, NULL, NULL, 1990, NULL),
	(5012, 1007, 0, '/denied/entries/0001007/ZorblaxRemixDemo.tzx.zip', NULL, 3000, NULL, 8, 7, NULL, 1, NULL, 4, NULL, NULL, NULL, NULL, NULL, 1990, 'demo'),
	(5013, 1010, 0, '/pub/sinclair/games/c/CafeRacer.tzx.zip', NULL, 14000, NULL, 8, 7, NULL, 0, NULL, 3, NULL, NULL, NULL, NULL, 'O', NULL, NULL),
	(5014, 1008, 0, '/pub/sinclair/zx81/q/QwertyQuest.p.zip', NULL, 900, NULL, 8, 7, NULL, 0, NULL, 19, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(5015, 1001, 0, '/pub/sinclair/games-inlays/z/ZorblaxsRevenge-Back.jpg', NULL, 90000, NULL, 6, 7, NULL, 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(5016, 1001, 0, '/pub/sinclair/games-inlays/z/ZorblaxsRevenge.jpg', NULL, 80000, NULL, 5, 7, NULL, 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(5017, 1003, 0, '/pub/sinclair/games-inlays/c/CrystalCavernsOfIxx.pdf', NULL, 300000, NULL, 5, 7, NULL, 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(5018, 1005, 0, '/pub/sinclair/games-inlays/s/SpreadsheetWizard-Box.png', NULL, 20000, NULL, 67, 7, NULL, 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL);
/*!40000 ALTER TABLE `downloads` ENABLE KEYS */;

-- Dumping structure for table zxdb.entries
CREATE TABLE IF NOT EXISTS `entries` (
  `id` int(11) DEFAULT NULL,
  `title` int(11) DEFAULT NULL,
  `is_xrated` int(11) DEFAULT NULL,
  `machinetype_id` int(11) DEFAULT NULL,
  `max_players` int(11) DEFAULT NULL,
  `genretype_id` int(11) DEFAULT NULL,
  `spot_genretype_id` int(11) DEFAULT NULL,
  `availabletype_id` int(11) DEFAULT NULL,
  `without_load_screen` int(11) DEFAULT NULL,
  `without_inlay` int(11) DEFAULT NULL,
  `language_id` int(11) DEFAULT NULL,
  `issue_id` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.entries: ~12 rows (approximately)
/*!40000 ALTER TABLE `entries` DISABLE KEYS */;
INSERT INTO `entries` (`id`, `title`, `is_xrated`, `machinetype_id`, `max_players`, `genretype_id`, `spot_genretype_id`, `availabletype_id`, `without_load_screen`, `without_inlay`, `language_id`, `issue_id`) VALUES
	(1001, 'Zorblax\'s Revenge', 0, 3, 2, 15, NULL, 'A', 0, 0, 'en', NULL),
	(1002, 'Blorb', 0, 5, 1, 21, NULL, 'D', 0, 0, 'en', NULL),
	(1003, 'Crystal Caverns of Ixx', 0, 8, 1, 5, NULL, 'S', 0, 0, 'en', NULL),
	(1004, 'Moonbase Mayhem', 0, 14, 1, 13, NULL, '?', 0, 0, NULL, NULL),
	(1005, 'Spreadsheet Wizard', 0, 3, 1, 34, NULL, 'A', 0, 0, 'en', NULL),
	(1007, 'Zorblax Remix', 0, 4, 1, 15, NULL, 'A', 0, 0, 'en', NULL),
	(1008, 'Qwerty Quest', 0, 19, 1, 5, NULL, 'A', 0, 0, 'en', NULL),
	(1009, 'Hyper Mouse', 0, 3, 1, 101, NULL, 'A', 0, 0, 'en', NULL),
	(1010, 'Café Racer', 0, 3, 1, 14, NULL, 'A', 0, 0, 'es', NULL),
	(1011, 'Duplicate Thing', 0, 3, 1, 13, NULL, '*', 0, 0, NULL, NULL),
	(1012, 'Never Was', 0, 3, 1, 13, NULL, 'N', 0, 0, NULL, NULL),
	(1013, 'Lost Tapes', 0, 3, 1, 13, NULL, NULL, 0, 0, NULL, NULL);
/*!40000 ALTER TABLE `entries` ENABLE KEYS */;

-- Dumping structure for table zxdb.extensions
CREATE TABLE IF NOT EXISTS `extensions` (
  `ext` int(11) DEFAULT NULL,
  `text` int(11) DEFAULT NULL,
  PRIMARY KEY (`ext`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.extensions: ~13 rows (approximately)
/*!40000 ALTER TABLE `extensions` DISABLE KEYS */;
INSERT INTO `extensions` (`ext`, `text`) VALUES
	('.dsk.zip', '+3 disk (DSK)'),
	('.pok', 'Pokes (POK)'),
	('.tzx.zip', 'Perfect tape (TZX)'),
	('.gif', 'Picture (GIF)'),
	('.scr', 'Screen dump (SCR)'),
	('.z80.zip', 'Snapshot (Z80)'),
	('.tap.zip', 'Tape (TAP)'),
	('.txt', 'Document (TXT)'),
	('.html', 'Webpage (HTML)'),
	('.p.zip', 'ZX81 tape (P)'),
	('.jpg', 'Picture (JPG)'),
	('.png', 'Picture (PNG)'),
	('.pdf', 'Document (PDF)');
/*!40000 ALTER TABLE `extensions` ENABLE KEYS */;

-- Dumping structure for table zxdb.filetypes
CREATE TABLE IF NOT EXISTS `filetypes` (
  `id` int(11) DEFAULT NULL,
  `text` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.filetypes: ~12 rows (approximately)
/*!40000 ALTER TABLE `filetypes` DISABLE KEYS */;
INSERT INTO `filetypes` (`id`, `text`) VALUES
	(0, 'Remote link'),
	(1, 'Loading screen'),
	(2, 'Running screen'),
	(8, 'Tape image'),
	(10, 'Snapshot image'),
	(11, 'Disk image'),
	(28, 'Instructions'),
	(74, 'POK pokes file'),
	(4, 'Inlay - Side'),
	(5, 'Inlay - Front'),
	(6, 'Inlay - Back'),
	(67, 'ZX Interface 2 cartridge box scan');
/*!40000 ALTER TABLE `filetypes` ENABLE KEYS */;

-- Dumping structure for table zxdb.genretypes
CREATE TABLE IF NOT EXISTS `genretypes` (
  `id` int(11) DEFAULT NULL,
  `text` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.genretypes: ~7 rows (approximately)
/*!40000 ALTER TABLE `genretypes` DISABLE KEYS */;
INSERT INTO `genretypes` (`id`, `text`) VALUES
	(5, 'Adventure Game: Text-Only'),
	(13, 'Arcade Game: Platform'),
	(14, 'Arcade Game: Race \'n\' Chase'),
	(15, 'Arcade Game: Shoot-em-up'),
	(21, 'Puzzle Game: Problem-Solving'),
	(34, 'General: Business'),
	(101, 'Hardware: Mouse');
/*!40000 ALTER TABLE `genretypes` ENABLE KEYS */;

-- Dumping structure for table zxdb.labels
CREATE TABLE IF NOT EXISTS `labels` (
  `id` int(11) DEFAULT NULL,
  `name` int(11) DEFAULT NULL,
  `country_id` int(11) DEFAULT NULL,
  `country2_id` int(11) DEFAULT NULL,
  `from_id` int(11) DEFAULT NULL,
  `owner_id` int(11) DEFAULT NULL,
  `was_renamed` int(11) DEFAULT NULL,
  `deceased` int(11) DEFAULT NULL,
  `link_wikipedia` int(11) DEFAULT NULL,
  `link_site` int(11) DEFAULT NULL,
  `labeltype_id` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.labels: ~6 rows (approximately)
/*!40000 ALTER TABLE `labels` DISABLE KEYS */;
INSERT INTO `labels` (`id`, `name`, `country_id`, `country2_id`, `from_id`, `owner_id`, `was_renamed`, `deceased`, `link_wikipedia`, `link_site`, `labeltype_id`) VALUES
	(501, 'Quantum Pixel Ltd', 'GB', NULL, NULL, NULL, 0, NULL, NULL, NULL, 'C'),
	(502, 'Budget Blasters', 'GB', NULL, NULL, NULL, 0, NULL, NULL, NULL, 'C'),
	(503, 'Ixx Software', 'ES', NULL, NULL, NULL, 0, NULL, NULL, NULL, 'C'),
	(601, 'J. Q. Coder', 'GB', NULL, NULL, NULL, 0, NULL, NULL, NULL, '+'),
	(602, 'Ann Artist', 'GB', NULL, NULL, NULL, 0, NULL, NULL, NULL, '+'),
	(603, 'Rosa "Ledger" Lopez', 'ES', NULL, NULL, NULL, 0, NULL, NULL, NULL, '+');
/*!40000 ALTER TABLE `labels` ENABLE KEYS */;

-- Dumping structure for table zxdb.languages
CREATE TABLE IF NOT EXISTS `languages` (
  `id` int(11) DEFAULT NULL,
  `text` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.languages: ~2 rows (approximately)
/*!40000 ALTER TABLE `languages` DISABLE KEYS */;
INSERT INTO `languages` (`id`, `text`) VALUES
	('en', 'English'),
	('es', 'Spanish');
/*!40000 ALTER TABLE `languages` ENABLE KEYS */;

-- Dumping structure for table zxdb.machinetypes
CREATE TABLE IF NOT EXISTS `machinetypes` (
  `id` int(11) DEFAULT NULL,
  `text` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.machinetypes: ~6 rows (approximately)
/*!40000 ALTER TABLE `machinetypes` DISABLE KEYS */;
INSERT INTO `machinetypes` (`id`, `text`) VALUES
	(3, 'ZX-Spectrum 48K'),
	(4, 'ZX-Spectrum 48K/128K'),
	(5, 'ZX-Spectrum 128K'),
	(8, 'ZX-Spectrum 128 +3'),
	(14, 'Pentagon 128'),
	(19, 'ZX81 1K');
/*!40000 ALTER TABLE `machinetypes` ENABLE KEYS */;

-- Dumping structure for table zxdb.members
CREATE TABLE IF NOT EXISTS `members` (
  `tag_id` int(11) DEFAULT NULL,
  `entry_id` int(11) DEFAULT NULL,
  `category_id` int(11) DEFAULT NULL,
  `member_seq` int(11) DEFAULT NULL,
  PRIMARY KEY (`tag_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.members: ~4 rows (approximately)
/*!40000 ALTER TABLE `members` DISABLE KEYS */;
INSERT INTO `members` (`tag_id`, `entry_id`, `category_id`, `member_seq`) VALUES
	(4001, 1001, 1, NULL),
	(4002, 1001, 1, NULL),
	(4003, 1001, 1, NULL),
	(4001, 1007, 1, NULL);
/*!40000 ALTER TABLE `members` ENABLE KEYS */;

-- Dumping structure for table zxdb.notes
CREATE TABLE IF NOT EXISTS `notes` (
  `id` int(11) DEFAULT NULL,
  `entry_id` int(11) DEFAULT NULL,
  `label_id` int(11) DEFAULT NULL,
  `notetype_id` int(11) DEFAULT NULL,
  `text` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.notes: ~4 rows (approximately)
/*!40000 ALTER TABLE `notes` DISABLE KEYS */;
INSERT INTO `notes` (`id`, `entry_id`, `label_id`, `notetype_id`, `text`) VALUES
	(1, 1001, NULL, 'R', 'Sequel to {Blorb|Quantum Pixel Ltd|1002}.\r\nTwo players take turns.'),
	(2, 1001, NULL, 'E', 'Crashes on level 9.'),
	(3, NULL, 501, 'R', 'A label note.'),
	(4, 1001, NULL, 'C', 'Credits are not shown.');
/*!40000 ALTER TABLE `notes` ENABLE KEYS */;

-- Dumping structure for table zxdb.publishers
CREATE TABLE IF NOT EXISTS `publishers` (
  `entry_id` int(11) DEFAULT NULL,
  `release_seq` int(11) DEFAULT NULL,
  `label_id` int(11) DEFAULT NULL,
  `publisher_seq` int(11) DEFAULT NULL,
  PRIMARY KEY (`entry_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.publishers: ~5 rows (approximately)
/*!40000 ALTER TABLE `publishers` DISABLE KEYS */;
INSERT INTO `publishers` (`entry_id`, `release_seq`, `label_id`, `publisher_seq`) VALUES
	(1001, 0, 501, 1),
	(1001, 1, 502, 1),
	(1002, 0, 501, 1),
	(1003, 0, 503, 1),
	(1007, 0, 502, 1);
/*!40000 ALTER TABLE `publishers` ENABLE KEYS */;

-- Dumping structure for table zxdb.relations
CREATE TABLE IF NOT EXISTS `relations` (
  `entry_id` int(11) DEFAULT NULL,
  `original_id` int(11) DEFAULT NULL,
  `relationtype_id` int(11) DEFAULT NULL,
  PRIMARY KEY (`entry_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.relations: ~2 rows (approximately)
/*!40000 ALTER TABLE `relations` DISABLE KEYS */;
INSERT INTO `relations` (`entry_id`, `original_id`, `relationtype_id`) VALUES
	(1001, 1009, 'h'),
	(1007, 1001, 'm');
/*!40000 ALTER TABLE `relations` ENABLE KEYS */;

-- Dumping structure for table zxdb.releases
CREATE TABLE IF NOT EXISTS `releases` (
  `entry_id` int(11) DEFAULT NULL,
  `release_seq` int(11) DEFAULT NULL,
  `release_year` int(11) DEFAULT NULL,
  `release_month` int(11) DEFAULT NULL,
  `release_day` int(11) DEFAULT NULL,
  `currency_id` int(11) DEFAULT NULL,
  `release_price` int(11) DEFAULT NULL,
  `budget_price` int(11) DEFAULT NULL,
  `microdrive_price` int(11) DEFAULT NULL,
  `disk_price` int(11) DEFAULT NULL,
  `cartridge_price` int(11) DEFAULT NULL,
  `book_isbn` int(11) DEFAULT NULL,
  `book_pages` int(11) DEFAULT NULL,
  PRIMARY KEY (`entry_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.releases: ~8 rows (approximately)
/*!40000 ALTER TABLE `releases` DISABLE KEYS */;
INSERT INTO `releases` (`entry_id`, `release_seq`, `release_year`, `release_month`, `release_day`, `currency_id`, `release_price`, `budget_price`, `microdrive_price`, `disk_price`, `cartridge_price`, `book_isbn`, `book_pages`) VALUES
	(1001, 0, 1985, 3, NULL, 'GBP', 7.95, NULL, NULL, NULL, NULL, NULL, NULL),
	(1001, 1, 1987, NULL, NULL, 'GBP', 1.99, NULL, NULL, NULL, NULL, NULL, NULL),
	(1002, 0, 1986, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(1003, 0, 1988, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(1004, 0, 1989, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(1005, 0, 1984, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(1007, 0, 1990, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
	(1010, 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL);
/*!40000 ALTER TABLE `releases` ENABLE KEYS */;

-- Dumping structure for table zxdb.schemetypes
CREATE TABLE IF NOT EXISTS `schemetypes` (
  `id` int(11) DEFAULT NULL,
  `text` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.schemetypes: ~3 rows (approximately)
/*!40000 ALTER TABLE `schemetypes` DISABLE KEYS */;
INSERT INTO `schemetypes` (`id`, `text`) VALUES
	('--', 'None'),
	('++', 'Undetermined'),
	('S7', 'SpeedLock 7');
/*!40000 ALTER TABLE `schemetypes` ENABLE KEYS */;

-- Dumping structure for table zxdb.scores
CREATE TABLE IF NOT EXISTS `scores` (
  `website_id` int(11) DEFAULT NULL,
  `entry_id` int(11) DEFAULT NULL,
  `score` int(11) DEFAULT NULL,
  `votes` int(11) DEFAULT NULL,
  PRIMARY KEY (`website_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.scores: ~3 rows (approximately)
/*!40000 ALTER TABLE `scores` DISABLE KEYS */;
INSERT INTO `scores` (`website_id`, `entry_id`, `score`, `votes`) VALUES
	(1, 1001, 8.25, 40),
	(1, 1007, 6.50, 3),
	(1, 1005, 7.00, 2);
/*!40000 ALTER TABLE `scores` ENABLE KEYS */;

-- Dumping structure for table zxdb.sourcetypes
CREATE TABLE IF NOT EXISTS `sourcetypes` (
  `id` int(11) DEFAULT NULL,
  `text` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.sourcetypes: ~2 rows (approximately)
/*!40000 ALTER TABLE `sourcetypes` DISABLE KEYS */;
INSERT INTO `sourcetypes` (`id`, `text`) VALUES
	('O', 'Original release (O)'),
	('R', 'Re-release (R)');
/*!40000 ALTER TABLE `sourcetypes` ENABLE KEYS */;

-- Dumping structure for table zxdb.tags
CREATE TABLE IF NOT EXISTS `tags` (
  `id` int(11) DEFAULT NULL,
  `name` int(11) DEFAULT NULL,
  `link` int(11) DEFAULT NULL,
  `comments` int(11) DEFAULT NULL,
  `tagtype_id` int(11) DEFAULT NULL,
  `tool_id` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.tags: ~3 rows (approximately)
/*!40000 ALTER TABLE `tags` DISABLE KEYS */;
INSERT INTO `tags` (`id`, `name`, `link`, `comments`, `tagtype_id`, `tool_id`) VALUES
	(4001, 'Kempston Joystick', NULL, NULL, 'Q', NULL),
	(4002, 'AY Sound', NULL, 'Plays; \'music\'', 'F', NULL),
	(4003, 'Space Theme', NULL, NULL, 'T', NULL);
/*!40000 ALTER TABLE `tags` ENABLE KEYS */;

-- Dumping structure for table zxdb.zxsr_captions
CREATE TABLE IF NOT EXISTS `zxsr_captions` (
  `id` int(11) DEFAULT NULL,
  `text` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_bin;

-- Dumping data for table zxdb.zxsr_captions: ~1 rows (approximately)
/*!40000 ALTER TABLE `zxsr_captions` DISABLE KEYS */;
INSERT INTO `zxsr_captions` (`id`, `text`) VALUES
	(1, 'semicolons; quotes \' and ) parens (');
/*!40000 ALTER TABLE `zxsr_captions` ENABLE KEYS */;

/*!40101 SET SQL_MODE=IFNULL(@OLD_SQL_MODE, '') */;
