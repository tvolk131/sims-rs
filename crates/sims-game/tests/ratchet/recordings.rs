//! The recordings the scenes are reached by.

use super::*;

/// The frames the original drew on lot 21 of the Downtown recording,
/// between updates (the capture's frame hook; the 97 updates the capture
/// lost, 2891 to 2987, drew theirs every 30 ticks as around them).
const DOWNTOWN_21_FRAMES: [u32; 146] = [
    1, 12, 42, 72, 102, 132, 162, 192, 222, 252, 282, 312, 342, 372, 402, 432, 462, 476, 506, 536,
    553, 583, 595, 608, 620, 650, 680, 695, 725, 755, 785, 815, 845, 867, 897, 927, 957, 987, 1017,
    1047, 1077, 1107, 1137, 1167, 1197, 1227, 1257, 1287, 1317, 1320, 1350, 1380, 1410, 1440, 1470,
    1500, 1530, 1560, 1590, 1620, 1650, 1680, 1710, 1740, 1770, 1800, 1828, 1838, 1851, 1881, 1890,
    1903, 1933, 1963, 1993, 2023, 2053, 2083, 2113, 2143, 2173, 2203, 2217, 2247, 2277, 2307, 2337,
    2367, 2385, 2386, 2416, 2446, 2476, 2506, 2536, 2566, 2596, 2626, 2656, 2686, 2716, 2746, 2776,
    2806, 2836, 2866, 2896, 2926, 2956, 2986, 3016, 3046, 3076, 3106, 3136, 3152, 3182, 3212, 3242,
    3272, 3302, 3332, 3362, 3392, 3422, 3452, 3482, 3512, 3542, 3572, 3602, 3632, 3662, 3692, 3722,
    3752, 3782, 3812, 3842, 3872, 3902, 3932, 3962, 3992, 4022, 4069,
];

/// The frames the original drew on lot 26 of the Downtown recording.
const DOWNTOWN_26_FRAMES: [u32; 140] = [
    1, 12, 42, 51, 81, 111, 141, 171, 201, 231, 261, 283, 296, 306, 322, 325, 335, 365, 395, 425,
    455, 485, 515, 545, 575, 605, 635, 665, 695, 725, 755, 785, 815, 845, 871, 901, 931, 948, 961,
    974, 1002, 1010, 1024, 1054, 1084, 1114, 1144, 1174, 1204, 1236, 1266, 1296, 1320, 1350, 1380,
    1410, 1440, 1470, 1500, 1530, 1531, 1560, 1590, 1620, 1650, 1680, 1710, 1740, 1770, 1800, 1830,
    1843, 1854, 1878, 1890, 1901, 1931, 1961, 1991, 2010, 2040, 2070, 2100, 2130, 2160, 2190, 2220,
    2249, 2281, 2311, 2313, 2343, 2373, 2403, 2433, 2463, 2493, 2523, 2553, 2583, 2613, 2643, 2673,
    2703, 2733, 2763, 2793, 2823, 2831, 2832, 2862, 2892, 2922, 2952, 2982, 3012, 3042, 3072, 3102,
    3132, 3162, 3192, 3222, 3252, 3282, 3312, 3342, 3372, 3402, 3410, 3440, 3470, 3500, 3530, 3560,
    3590, 3620, 3650, 3680, 3710,
];

/// The frames the original drew on house 5 at the end of the second
/// recording: seg3u's, then Scenario 4's seg4a to seg4k, counted from the
/// load. 45 follow seg4j's update 861 (leg update 16955), while the Help
/// topics window stopped the updates.
const HOME_5_FRAMES: [u32; 693] = [
    1, 18, 19, 49, 79, 109, 121, 151, 181, 211, 241, 271, 301, 331, 361, 391, 421, 451, 481, 511,
    541, 571, 601, 631, 661, 691, 721, 751, 781, 811, 841, 871, 901, 931, 961, 991, 1021, 1051,
    1081, 1111, 1141, 1171, 1201, 1231, 1261, 1291, 1321, 1351, 1381, 1411, 1441, 1471, 1501, 1531,
    1561, 1591, 1621, 1651, 1681, 1711, 1741, 1771, 1801, 1831, 1861, 1891, 1921, 1951, 1981, 2011,
    2041, 2071, 2101, 2131, 2161, 2191, 2221, 2251, 2281, 2311, 2341, 2371, 2401, 2431, 2461, 2491,
    2521, 2534, 2535, 2565, 2566, 2577, 2594, 2624, 2654, 2684, 2714, 2744, 2774, 2804, 2834, 2847,
    2877, 2907, 2937, 2967, 2997, 3027, 3057, 3087, 3117, 3147, 3177, 3207, 3237, 3267, 3297, 3327,
    3357, 3387, 3417, 3447, 3477, 3507, 3537, 3567, 3597, 3627, 3657, 3687, 3717, 3747, 3777, 3807,
    3837, 3867, 3897, 3927, 3957, 3987, 4017, 4047, 4077, 4107, 4137, 4167, 4197, 4227, 4257, 4287,
    4317, 4347, 4377, 4407, 4437, 4467, 4497, 4527, 4557, 4587, 4617, 4647, 4677, 4707, 4737, 4767,
    4788, 4789, 4819, 4849, 4879, 4909, 4939, 4969, 4999, 5029, 5059, 5089, 5119, 5149, 5179, 5209,
    5239, 5269, 5299, 5329, 5359, 5389, 5419, 5449, 5479, 5509, 5539, 5569, 5599, 5629, 5659, 5689,
    5719, 5749, 5779, 5809, 5839, 5869, 5899, 5929, 5959, 5989, 6019, 6049, 6079, 6109, 6139, 6169,
    6199, 6229, 6259, 6289, 6319, 6349, 6379, 6409, 6439, 6469, 6499, 6529, 6559, 6589, 6619, 6649,
    6679, 6709, 6739, 6769, 6786, 6787, 6817, 6847, 6877, 6907, 6937, 6967, 6997, 7027, 7057, 7087,
    7117, 7147, 7177, 7207, 7237, 7267, 7297, 7327, 7357, 7387, 7417, 7447, 7477, 7507, 7537, 7567,
    7597, 7627, 7657, 7687, 7717, 7747, 7777, 7807, 7837, 7867, 7897, 7927, 7957, 7987, 8017, 8047,
    8077, 8107, 8137, 8167, 8197, 8227, 8257, 8287, 8317, 8347, 8377, 8407, 8437, 8467, 8497, 8527,
    8557, 8587, 8617, 8647, 8677, 8707, 8737, 8767, 8797, 8827, 8857, 8887, 8917, 8947, 8977, 9007,
    9037, 9067, 9097, 9127, 9157, 9187, 9217, 9247, 9277, 9307, 9337, 9367, 9397, 9427, 9457, 9487,
    9517, 9547, 9577, 9607, 9637, 9667, 9697, 9727, 9757, 9787, 9817, 9847, 9877, 9907, 9937, 9967,
    9997, 10027, 10057, 10087, 10117, 10147, 10177, 10207, 10237, 10267, 10297, 10327, 10357,
    10387, 10417, 10447, 10477, 10507, 10537, 10567, 10597, 10627, 10657, 10687, 10717, 10747,
    10777, 10807, 10824, 10825, 10855, 10885, 10915, 10945, 10975, 11005, 11035, 11065, 11095,
    11125, 11155, 11185, 11215, 11245, 11275, 11305, 11335, 11365, 11395, 11425, 11455, 11485,
    11515, 11545, 11575, 11605, 11635, 11665, 11695, 11725, 11755, 11785, 11815, 11845, 11875,
    11905, 11935, 11965, 11995, 12025, 12055, 12085, 12115, 12145, 12175, 12205, 12235, 12265,
    12295, 12325, 12355, 12385, 12415, 12445, 12475, 12505, 12535, 12565, 12595, 12625, 12655,
    12685, 12715, 12745, 12775, 12805, 12835, 12865, 12895, 12925, 12955, 12985, 13015, 13045,
    13075, 13105, 13135, 13165, 13195, 13225, 13255, 13285, 13315, 13319, 13320, 13350, 13380,
    13410, 13440, 13470, 13500, 13530, 13560, 13590, 13591, 13621, 13651, 13681, 13711, 13741,
    13771, 13801, 13831, 13861, 13891, 13921, 13951, 13981, 14011, 14041, 14071, 14101, 14102,
    14132, 14162, 14192, 14222, 14252, 14282, 14312, 14342, 14372, 14402, 14432, 14433, 14463,
    14493, 14523, 14553, 14583, 14613, 14643, 14673, 14703, 14733, 14763, 14793, 14823, 14853,
    14883, 14899, 14929, 14959, 14989, 15019, 15049, 15057, 15087, 15117, 15147, 15177, 15207,
    15237, 15267, 15297, 15327, 15357, 15387, 15417, 15447, 15477, 15507, 15537, 15567, 15597,
    15627, 15657, 15687, 15717, 15747, 15777, 15807, 15837, 15867, 15897, 15914, 15944, 15974,
    16004, 16034, 16064, 16094, 16124, 16154, 16184, 16214, 16244, 16274, 16304, 16334, 16364,
    16394, 16424, 16454, 16484, 16514, 16521, 16551, 16581, 16611, 16641, 16671, 16701, 16731,
    16761, 16775, 16805, 16835, 16865, 16895, 16925, 16955, 16955, 16955, 16955, 16955, 16955,
    16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955,
    16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955,
    16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955,
    16985, 17015, 17045, 17075, 17105, 17135, 17165, 17195, 17225, 17255, 17285, 17315, 17345,
    17375, 17405, 17435, 17465, 17495, 17525, 17555, 17585, 17615, 17645, 17675, 17705, 17735,
    17765, 17795, 17825, 17855, 17885, 17915, 17945, 17975, 17976, 18006, 18036, 18066, 18096,
    18126, 18156, 18186, 18216, 18246, 18276, 18306, 18336, 18366, 18396, 18426, 18427, 18457,
    18487, 18517, 18547, 18577, 18607, 18637, 18667, 18697, 18727, 18757, 18787, 18817, 18847,
];

/// The frames the original drew on house 69 of the Downtown recording
/// (Scenario 3's `house69-pet-20261127`, seg5d to seg6h), counted from the
/// lot's load: each segment's frame watch, its updates offset by the
/// segments before it.
const HOUSE_69_FRAMES: [u32; 556] = [
    3, 4, 24, 54, 84, 114, 144, 174, 175, 196, 226, 256, 286, 316, 346, 376, 406, 436, 466, 496,
    526, 556, 586, 616, 646, 676, 706, 736, 766, 767, 797, 827, 857, 887, 917, 947, 977, 978, 1008,
    1038, 1068, 1098, 1128, 1158, 1188, 1218, 1248, 1249, 1279, 1309, 1339, 1369, 1399, 1429, 1459,
    1489, 1519, 1549, 1579, 1609, 1639, 1643, 1673, 1703, 1733, 1759, 1785, 1815, 1845, 1856, 1886,
    1916, 1946, 1976, 2006, 2036, 2066, 2096, 2126, 2156, 2186, 2216, 2246, 2247, 2277, 2307, 2337,
    2367, 2397, 2427, 2457, 2487, 2517, 2518, 2548, 2578, 2608, 2638, 2668, 2698, 2728, 2758, 2759,
    2789, 2819, 2849, 2879, 2909, 2939, 2940, 2970, 3000, 3030, 3060, 3090, 3120, 3150, 3180, 3210,
    3240, 3270, 3300, 3330, 3360, 3390, 3420, 3450, 3480, 3510, 3540, 3570, 3600, 3630, 3660, 3690,
    3720, 3750, 3780, 3810, 3840, 3870, 3900, 3930, 3960, 3990, 4020, 4050, 4080, 4110, 4140, 4170,
    4200, 4230, 4260, 4290, 4320, 4350, 4380, 4381, 4411, 4441, 4471, 4501, 4531, 4561, 4591, 4621,
    4651, 4681, 4711, 4741, 4771, 4801, 4831, 4851, 4865, 4883, 4913, 4943, 4973, 4991, 5008, 5038,
    5068, 5098, 5128, 5158, 5188, 5218, 5248, 5278, 5308, 5338, 5368, 5398, 5428, 5429, 5459, 5489,
    5519, 5549, 5579, 5609, 5639, 5640, 5670, 5700, 5730, 5760, 5790, 5820, 5850, 5880, 5910, 5940,
    5970, 6000, 6030, 6060, 6090, 6120, 6150, 6180, 6210, 6240, 6270, 6300, 6326, 6346, 6376, 6406,
    6436, 6466, 6496, 6511, 6536, 6554, 6574, 6596, 6626, 6656, 6686, 6716, 6746, 6776, 6806, 6836,
    6866, 6867, 6897, 6927, 6957, 6987, 7017, 7047, 7077, 7107, 7137, 7138, 7168, 7198, 7228, 7258,
    7288, 7318, 7348, 7378, 7408, 7438, 7468, 7498, 7528, 7558, 7588, 7618, 7648, 7678, 7708, 7738,
    7768, 7798, 7813, 7826, 7840, 7870, 7900, 7930, 7960, 7990, 8020, 8050, 8080, 8110, 8140, 8170,
    8200, 8230, 8260, 8290, 8320, 8350, 8380, 8410, 8440, 8470, 8500, 8530, 8560, 8590, 8620, 8650,
    8680, 8710, 8740, 8770, 8800, 8830, 8860, 8890, 8920, 8950, 8980, 9010, 9040, 9041, 9071, 9101,
    9131, 9161, 9185, 9200, 9227, 9242, 9262, 9280, 9310, 9340, 9370, 9400, 9430, 9460, 9490, 9520,
    9521, 9551, 9581, 9611, 9641, 9671, 9701, 9731, 9761, 9791, 9821, 9822, 9852, 9882, 9912, 9942,
    9972, 10002, 10032, 10062, 10092, 10122, 10152, 10182, 10183, 10213, 10243, 10273, 10303,
    10333, 10363, 10393, 10423, 10453, 10454, 10484, 10514, 10544, 10574, 10604, 10634, 10664,
    10694, 10724, 10754, 10784, 10814, 10844, 10874, 10875, 10905, 10935, 10965, 10995, 11025,
    11055, 11085, 11115, 11116, 11146, 11176, 11206, 11236, 11266, 11296, 11326, 11356, 11386,
    11387, 11417, 11447, 11477, 11507, 11537, 11567, 11597, 11627, 11657, 11658, 11688, 11718,
    11748, 11778, 11808, 11838, 11868, 11898, 11928, 11958, 11988, 12018, 12048, 12078, 12108,
    12138, 12168, 12198, 12228, 12251, 12277, 12307, 12337, 12367, 12397, 12427, 12457, 12487,
    12517, 12547, 12577, 12607, 12637, 12667, 12697, 12727, 12757, 12787, 12817, 12847, 12877,
    12907, 12908, 12938, 12968, 12998, 13028, 13058, 13088, 13118, 13137, 13164, 13189, 13219,
    13249, 13279, 13309, 13339, 13369, 13399, 13429, 13459, 13489, 13490, 13520, 13550, 13580,
    13610, 13640, 13670, 13700, 13730, 13760, 13790, 13791, 13821, 13851, 13881, 13911, 13941,
    13971, 14001, 14031, 14061, 14091, 14121, 14122, 14152, 14182, 14212, 14242, 14272, 14302,
    14332, 14362, 14392, 14422, 14452, 14453, 14483, 14513, 14543, 14573, 14603, 14633, 14663,
    14693, 14723, 14753, 14754, 14784, 14814, 14844, 14874, 14904, 14934, 14964, 14994, 14995,
    15025, 15055, 15085, 15115, 15145, 15175, 15205, 15235, 15265, 15295, 15325, 15326, 15356,
    15386, 15416,
];

/// The saved frames of house 69 whose arena words had bit 15 set as the
/// original read them (`0x4746e4`): those the recording's entry dump shows
/// with it, object then frame index.
const HOUSE_69_TREE_BITS: [(u16, usize); 73] = [
    (7, 1),
    (11, 1),
    (13, 1),
    (16, 2),
    (59, 1),
    (59, 2),
    (71, 1),
    (74, 1),
    (83, 1),
    (89, 1),
    (90, 1),
    (102, 1),
    (114, 1),
    (115, 1),
    (116, 1),
    (117, 1),
    (118, 1),
    (122, 1),
    (132, 1),
    (133, 1),
    (134, 1),
    (135, 1),
    (142, 1),
    (142, 2),
    (145, 2),
    (148, 1),
    (155, 1),
    (158, 1),
    (181, 1),
    (182, 1),
    (201, 1),
    (208, 1),
    (209, 1),
    (210, 1),
    (211, 1),
    (213, 1),
    (214, 1),
    (215, 1),
    (217, 1),
    (218, 1),
    (221, 1),
    (224, 1),
    (229, 1),
    (230, 1),
    (232, 1),
    (233, 1),
    (234, 1),
    (235, 1),
    (236, 1),
    (237, 1),
    (239, 1),
    (240, 1),
    (243, 1),
    (244, 1),
    (245, 1),
    (246, 1),
    (247, 1),
    (250, 1),
    (251, 1),
    (255, 1),
    (256, 1),
    (257, 1),
    (259, 1),
    (261, 1),
    (262, 1),
    (263, 1),
    (265, 1),
    (266, 1),
    (269, 1),
    (295, 1),
    (298, 1),
    (301, 1),
    (355, 1),
];

/// The trips the recordings make: the Magic Town portal round trip
/// (`goth-magic-town-portal-20261127`), where Bella leaves the Goth house
/// by the hole for lot 96, buys at the food cart and goes home; and the
/// Downtown date (`goth-downtown-date-outfit-20261127`), where she takes
/// the cab to lot 21, kisses her date and cancels it, takes the cab on to
/// the clothing shop on lot 26, buys the Formalwear through the outfit
/// editor, cancels a second editor and takes the cab home. That game goes
/// on into the night on lot 5 (Scenario 4's recording), then, from the
/// neighborhood view, opens house 69 with its dog (Scenario 3's).
pub(super) const RECORDINGS: [Recording; 2] = [
    Recording {
        name: "magic-town-portal",
        archive: "magic-town-portal-after-departure.tar",
        archive_sha256: "6f536c2ed148273666d38610d49a4b8bf2e79a685a6ec94eb6e10dcd295527c3",
        home: 5,
        traveler: 18,
        saved: 33,
        from_tree: false,
        action_serial: None,
        host_clock: 4_946_598,
        // After the map screen, before the home lot's departure save
        // (`0x43fb1b -> 0x43fba4`, which draws 64 for the recreated indicator
        // pair). The game's avatar registry keeps the adult skeleton across the
        // trip, so lot 96's load does not read its catalog again.
        crt_at_departure: 1_139_526_684,
        held_lists: &[],
        legs: &[
            Leg {
                house: 96,
                via: Via::Depart,
                frames: None,
                inputs: &[
                    (1, Input::Options),
                    (488, Input::Pause),
                    (578, Input::Unpause),
                    (
                        944,
                        Input::Choose {
                            person: 959,
                            object: 429,
                        },
                    ),
                    (1034, Input::Pause),
                    (1124, Input::Unpause),
                    (1575, Input::Pause),
                    (1665, Input::Unpause),
                    // Go Home through the hole.
                    (
                        2224,
                        Input::Choose {
                            person: 959,
                            object: 537,
                        },
                    ),
                ],
                answers: &[],
                panels: &[],
                asks_trip_at: Some(2492),
                leaves_after: Some(2492),
                // The update that asks to go home.
                checks: &[(2492, [259_138, 806_183_168, 3_362_678_232, 2_088_731_831])],
                global_from: None,
            },
            Leg {
                house: 5,
                via: Via::Home,
                frames: None,
                // The recording's unpause at update 463 comes after the
                // last scene (408): the replay does not reach it, so it is
                // left out.
                inputs: &[(373, Input::Pause)],
                answers: &[
                    // The Help System's question, No.
                    Reply {
                        update: 3,
                        caller: 15,
                        status: 3,
                        pressed: true,
                    },
                    // A notice, OK.
                    Reply {
                        update: 31,
                        caller: 362,
                        status: 2,
                        pressed: true,
                    },
                    // Four notices, closed with no press.
                    Reply {
                        update: 101,
                        caller: 360,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 101,
                        caller: 363,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 101,
                        caller: 364,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 101,
                        caller: 365,
                        status: 2,
                        pressed: false,
                    },
                ],
                panels: &[],
                asks_trip_at: None,
                leaves_after: None,
                checks: &[
                    (1, [94_440, 902_173_813, 3_202_590_978, 968_249_527]),
                    (2, [94_441, 104_925_104, 3_202_590_978, 968_249_527]),
                ],
                global_from: None,
            },
        ],
    },
    Recording {
        name: "downtown-date-outfit",
        archive: "downtown-date-outfit-after-departure.tar",
        archive_sha256: "75c3448a84d3aca566d1ca9d760ae826a587cf22d0aed6bf6630780cec750a76",
        home: 5,
        traveler: 18,
        saved: 33,
        // The phone's Go Downtown, from its tree.
        from_tree: true,
        action_serial: Some(122),
        host_clock: 7_787_115,
        // At seg2k-lot5's last update; the home lot's departure save draws 64
        // for the recreated indicator pair before lot 21's load starts.
        crt_at_departure: 3_441_510_286,
        // The portal's list (Set To Next mode 4), which the home leg's
        // night needs in the order the original's game kept it.
        held_lists: &[6],
        legs: &[
            Leg {
                house: 21,
                via: Via::Depart,
                frames: Some(&DOWNTOWN_21_FRAMES),
                inputs: &[
                    (1, Input::Options),
                    // The date's kiss (action 134), and its cancel.
                    (
                        621,
                        Input::Named {
                            person: 811,
                            object: 46,
                            text: "Kiss",
                        },
                    ),
                    (
                        1441,
                        Input::Cancel {
                            person: 811,
                            uid: 134,
                        },
                    ),
                    // The phone's cab, Go Somewhere Else, and the map's
                    // lot 26.
                    (
                        1904,
                        Input::Routine {
                            person: 811,
                            object: 239,
                            routine: 4100,
                        },
                    ),
                ],
                // The map's lot picker, house 26.
                panels: &[(4039, SpecialPanelRequest::DowntownLotPicker, Panel::Lot(26))],
                answers: &[
                    // The cab's "Do you need a ride?", Yes.
                    Reply {
                        update: 2385,
                        caller: 811,
                        status: 2,
                        pressed: true,
                    },
                ],
                asks_trip_at: Some(4040),
                leaves_after: Some(4069),
                checks: &[
                    (1, [247_781, 7_787_115, 4_086_003_230, 457_646_526]),
                    // The map's pick asks for the trip on.
                    (4040, [251_820, 944_647_505, 2_274_266_007, 1_753_417_928]),
                    (4069, [251_849, 3_050_477_612, 2_274_266_007, 1_753_417_928]),
                ],
                // From the zoom out after the kiss's cancel.
                global_from: Some(1501),
            },
            Leg {
                house: 26,
                via: Via::On {
                    host_clock: 8_846_399,
                },
                frames: Some(&DOWNTOWN_26_FRAMES),
                inputs: &[
                    (1, Input::Options),
                    // Buy... Formalwear twice: the first walk ends without
                    // the purchase, the second opens the outfit editor,
                    // whose second outfit the player takes.
                    (
                        336,
                        Input::Named {
                            person: 739,
                            object: 681,
                            text: "Formalwear",
                        },
                    ),
                    (
                        1025,
                        Input::Named {
                            person: 739,
                            object: 681,
                            text: "Formalwear",
                        },
                    ),
                    (1441, Input::Pause),
                    (1531, Input::Unpause),
                    // The phone's cab, Go Home, and the second outfit
                    // editor (the cab's wait), cancelled.
                    (
                        1902,
                        Input::Routine {
                            person: 739,
                            object: 281,
                            routine: 4219,
                        },
                    ),
                ],
                answers: &[
                    // The cab home's question, Yes.
                    Reply {
                        update: 2831,
                        caller: 739,
                        status: 2,
                        pressed: true,
                    },
                ],
                // The first outfit editor takes the second outfit; the
                // second (the cab's wait) is cancelled.
                panels: &[
                    (
                        1206,
                        SpecialPanelRequest::WardrobeShop {
                            person: 739,
                            mode: 1,
                        },
                        Panel::Selection {
                            accepted: true,
                            index: 1,
                        },
                    ),
                    (
                        2251,
                        SpecialPanelRequest::WardrobeShop {
                            person: 739,
                            mode: 1,
                        },
                        Panel::Selection {
                            accepted: false,
                            index: 0,
                        },
                    ),
                ],
                asks_trip_at: Some(3688),
                leaves_after: Some(3710),
                checks: &[
                    (1, [277_368, 8_846_399, 4_027_211_357, 3_086_362_168]),
                    // The cab home asks for the trip.
                    (3688, [280_965, 3_959_484_721, 4_142_860_001, 2_745_887_189]),
                    (3710, [280_987, 3_502_252_398, 4_142_860_001, 2_745_887_189]),
                ],
                // From the first outfit editor's preview.
                global_from: Some(1206),
            },
            // Home, then on into the night: Scenario 4's recording
            // (`goth-night-ui-chrome-20261127`, seg4a to seg4k) follows on
            // from this leg's 52 updates (seg3u), so its update u of a
            // segment is this leg's u plus the segment's offset: seg4a 52,
            // seg4b 13319, seg4c 13634, seg4d 13807, seg4e 13899, seg4f
            // 14081, seg4g 14714, seg4h 15190, seg4i 15837, seg4j 16094,
            // seg4k 17555 (docs/decisions/20261129-ratchet-scenario4-goth-night.md).
            Leg {
                house: 5,
                via: Via::Home,
                frames: Some(&HOME_5_FRAMES),
                inputs: &[
                    // seg4a 2693: 21's animator refresh, which no input explains.
                    (2745, Input::Refresh { person: 21 }),
                    // seg4b: the rotate button (1 to 0), the portrait click
                    // on 18, and key p twice.
                    (13343, Input::Rotate(0)),
                    (13441, Input::Select { person: 18 }),
                    (13501, Input::Pause),
                    (13591, Input::Unpause),
                    // seg4c, paused from 18 to seg4f's 20: the pointer
                    // reaches 21, which lists 18's pie menu on it.
                    (13652, Input::Pause),
                    (
                        13744,
                        Input::List {
                            person: 18,
                            object: 21,
                        },
                    ),
                    (14102, Input::Unpause),
                    // seg4f 142 to 351, paused.
                    (14223, Input::Pause),
                    (14433, Input::Unpause),
                    // seg4g: the portrait click on 16.
                    (14794, Input::Select { person: 16 }),
                    // seg4h: the press on an object opened 16's pie menu after
                    // frame 15417 (seg4h 197, still in the normal main loop
                    // 0x5d6018); pass 15418..=15447 (seg4h 227) is the first
                    // frame in the pie menu's modal loop (0x48d0a3 -> 0x5eba8d).
                    // seg4j's Escape closed it after frame 16154 (seg4j 30,
                    // still in 0x48d0a3 -> 0x5eba8d); pass 16155..=16184
                    // (seg4j 60) returns to 0x5d6018.
                    (15418, Input::Menu(true)),
                    (16155, Input::Menu(false)),
                    // seg4j and seg4k: the panel buttons the capture pressed
                    // (job at seg4j 261, house at seg4j 544, and needs after
                    // frame 18246 / seg4k 661, releasing at seg4k 667 so pass
                    // 18247..=18276 / seg4k 691 handles the Needs press).
                    (16365, Input::Panel(LivePanel::Job)),
                    (16665, Input::Panel(LivePanel::House)),
                    // seg4k 331 to 420 and 782 to 871, paused.
                    (17886, Input::Pause),
                    (17976, Input::Unpause),
                    (18247, Input::Panel(LivePanel::Needs)),
                    (18337, Input::Pause),
                    (18427, Input::Unpause),
                ],
                answers: &[
                    // The trip's tail asks; the answer came with no press.
                    Reply {
                        update: 18,
                        caller: 15,
                        status: 3,
                        pressed: false,
                    },
                    // seg4a's six dialogs, each closed by the game's own
                    // timer with no input.
                    Reply {
                        update: 2534,
                        caller: 21,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 2565,
                        caller: 21,
                        status: 3,
                        pressed: false,
                    },
                    Reply {
                        update: 4788,
                        caller: 21,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 6786,
                        caller: 21,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 10_824,
                        caller: 21,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 13_319,
                        caller: 8,
                        status: 2,
                        pressed: false,
                    },
                ],
                panels: &[],
                asks_trip_at: None,
                // seg4k's last update, where the replay hands off to house
                // 69. The recording ran the lot on through seg5a and left
                // it for the neighborhood view in seg5b, which the replay
                // skips (docs/decisions/20261130-ratchet-scenario3-house69-pet.md).
                leaves_after: Some(18_847),
                checks: &[
                    (1, [101_229, 263_395_280, 11_154_055, 1_353_842_904]),
                    (18, [101_246, 2_990_799_566, 11_154_055, 1_353_842_904]),
                    // seg4a 2692, the last update before the original's
                    // frames draw from the global stream.
                    (2744, [103_972, 4_087_676_714, 11_154_055, 3_307_541_592]),
                    // The segments' last updates, seg4a to seg4j.
                    (
                        13_319,
                        [114_547, 2_335_157_527, 1_850_247_632, 2_749_212_584],
                    ),
                    (
                        13_634,
                        [114_772, 3_245_699_017, 1_850_247_632, 2_749_212_584],
                    ),
                    (
                        13_807,
                        [114_789, 3_259_550_972, 1_850_247_632, 2_749_212_584],
                    ),
                    (
                        14_714,
                        [115_192, 1_292_930_479, 1_850_247_632, 2_749_212_584],
                    ),
                    (15_190, [115_668, 78_725_207, 1_850_247_632, 2_749_212_584]),
                    (
                        15_837,
                        [116_315, 3_644_139_759, 1_850_247_632, 2_749_212_584],
                    ),
                    (
                        16_094,
                        [116_572, 2_915_303_965, 1_850_247_632, 2_749_212_584],
                    ),
                    (
                        17_555,
                        [118_033, 3_606_319_073, 2_000_216_954, 3_338_744_855],
                    ),
                    (18_847, [119_145, 243_540_264, 3_705_930_772, 3_338_744_855]),
                ],
                // From seg4a 2693 the original's frames draw from the global
                // stream; nothing on the lot does (Scenario 4's residual 2).
                global_from: Some(2745),
            },
            // House 69 with its dog, opened from the neighborhood view:
            // Scenario 3's recording (`house69-pet-20261127`, seg5d to
            // seg6h). Its update u of a segment is this leg's u plus the
            // segment's offset, the updates of the segments before it
            // (docs/decisions/20261130-ratchet-scenario3-house69-pet.md).
            // The inputs mirror the sims-vm replay's
            // (tests/integration/scenario3.rs): the pauses (key p), the
            // animator refreshes no input explains, the portrait clicks,
            // the pie listings and the picks from them.
            Leg {
                house: 69,
                via: Via::Load {
                    crt: 220_836_183,
                    tree_bits: &HOUSE_69_TREE_BITS,
                },
                frames: Some(&HOUSE_69_FRAMES),
                inputs: &[
                    (85, Input::Pause),                    // seg5d 85
                    (175, Input::Unpause),                 // seg5d 175
                    (677, Input::Pause),                   // seg5e 467
                    (767, Input::Unpause),                 // seg5f 1
                    (828, Input::Select { person: 9 }),    // seg5f 62
                    (888, Input::Pause),                   // seg5f 122
                    (978, Input::Unpause),                 // seg5f 212
                    (1159, Input::Pause),                  // seg5f 393
                    (1249, Input::Unpause),                // seg5f 483
                    (1550, Input::Select { person: 274 }), // seg5h 64
                    (
                        1580,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5h 94
                    (
                        1580,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5h 94
                    (
                        1857,
                        Input::Pick {
                            person: 274,
                            routine: 8276,
                        },
                    ), // seg5h 371
                    (2157, Input::Pause),                  // seg5i 99
                    (2247, Input::Unpause),                // seg5i 189
                    (2428, Input::Pause),                  // seg5i 370
                    (2518, Input::Unpause),                // seg5i 460
                    (2669, Input::Pause),                  // seg5j 11
                    (2759, Input::Unpause),                // seg5j 101
                    (2850, Input::Pause),                  // seg5j 192
                    (2940, Input::Unpause),                // seg5j 282
                    (
                        3271,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5k 103
                    (
                        3271,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5k 103
                    (4291, Input::Pause),                  // seg5m 13
                    (4381, Input::Unpause),                // seg5n 13
                    (
                        4802,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5n 434
                    (
                        4832,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5n 464
                    (
                        4974,
                        Input::Highlight {
                            person: 274,
                            routine: 8290,
                        },
                    ), // seg5o 19
                    (
                        5009,
                        Input::Pick {
                            person: 274,
                            routine: 8290,
                        },
                    ), // seg5o 54
                    (5339, Input::Pause),                  // seg5o 384
                    (5429, Input::Unpause),                // seg5o 474
                    (5580, Input::Pause),                  // seg5o 625
                    (5640, Input::Unpause),                // seg5o 685
                    (
                        6001,
                        Input::List {
                            person: 274,
                            object: 384,
                        },
                    ), // seg5p 196
                    (
                        6031,
                        Input::List {
                            person: 274,
                            object: 161,
                        },
                    ), // seg5p 226
                    (
                        6211,
                        Input::List {
                            person: 274,
                            object: 384,
                        },
                    ), // seg5p 406
                    (
                        6241,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5p 436
                    (
                        6271,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5p 466
                    (
                        6437,
                        Input::List {
                            person: 274,
                            object: 384,
                        },
                    ), // seg5s 4
                    (
                        6467,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5s 34
                    (
                        6497,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5s 64
                    (
                        6575,
                        Input::Highlight {
                            person: 274,
                            routine: 8290,
                        },
                    ), // seg5s 142
                    (
                        6627,
                        Input::Pick {
                            person: 274,
                            routine: 8290,
                        },
                    ), // seg5s 194
                    (
                        6657,
                        Input::List {
                            person: 274,
                            object: 384,
                        },
                    ), // seg5s 224
                    (6777, Input::Pause),                  // seg5s 344
                    (6867, Input::Unpause),                // seg5s 434
                    (6867, Input::Refresh { person: 161 }), // seg5s 434
                    (7048, Input::Pause),                  // seg5s 615
                    (7048, Input::Refresh { person: 160 }), // seg5s 615
                    (7138, Input::Unpause),                // seg5s 705
                    (
                        7529,
                        Input::Cancel {
                            person: 274,
                            uid: 2377,
                        },
                    ), // seg5u 46
                    (
                        7589,
                        Input::Cancel {
                            person: 274,
                            uid: 2397,
                        },
                    ), // seg5u 106
                    (7679, Input::Select { person: 9 }),   // seg5u 196
                    (
                        7871,
                        Input::List {
                            person: 9,
                            object: 384,
                        },
                    ), // seg5u 388
                    (
                        7901,
                        Input::List {
                            person: 9,
                            object: 160,
                        },
                    ), // seg5u 418
                    (
                        8081,
                        Input::List {
                            person: 9,
                            object: 384,
                        },
                    ), // seg5u 598
                    (
                        8141,
                        Input::List {
                            person: 9,
                            object: 384,
                        },
                    ), // seg5u 658
                    (
                        8381,
                        Input::List {
                            person: 9,
                            object: 384,
                        },
                    ), // seg5u 898
                    (8651, Input::Select { person: 274 }), // seg5v 68
                    (8681, Input::Pause),                  // seg5v 98
                    (
                        8741,
                        Input::List {
                            person: 274,
                            object: 301,
                        },
                    ), // seg5v 158
                    (
                        8771,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5v 188
                    (9041, Input::Unpause),                // seg5w 28
                    (9041, Input::Refresh { person: 160 }), // seg5w 28
                    (
                        9132,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5x 21
                    (
                        9162,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5x 51
                    (
                        9243,
                        Input::Highlight {
                            person: 274,
                            routine: 8290,
                        },
                    ), // seg5x 132
                    (
                        9281,
                        Input::Pick {
                            person: 274,
                            routine: 8290,
                        },
                    ), // seg5x 170
                    (9461, Input::Pause),                  // seg5x 350
                    (9521, Input::Unpause),                // seg5x 410
                    (9732, Input::Pause),                  // seg5x 621
                    (9822, Input::Unpause),                // seg5x 711
                    (
                        10_003,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5y 102
                    (10_093, Input::Pause),                // seg5y 192
                    (10_183, Input::Unpause),              // seg5y 282
                    (10_364, Input::Pause),                // seg5y 463
                    (10_454, Input::Unpause),              // seg5y 553
                    (10_635, Input::Pause),                // seg5z 4
                    (10_875, Input::Unpause),              // seg6a 14
                    (11_026, Input::Pause),                // seg6a 165
                    (11_116, Input::Unpause),              // seg6a 255
                    (11_297, Input::Pause),                // seg6a 436
                    (11_387, Input::Unpause),              // seg6a 526
                    (11_568, Input::Pause),                // seg6a 707
                    (11_658, Input::Unpause),              // seg6a 797
                    (
                        11_959,
                        Input::List {
                            person: 274,
                            object: 384,
                        },
                    ), // seg6c 28
                    (
                        12_019,
                        Input::List {
                            person: 274,
                            object: 58,
                        },
                    ), // seg6c 88
                    (
                        12_109,
                        Input::List {
                            person: 274,
                            object: 384,
                        },
                    ), // seg6c 178
                    (
                        12_169,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg6c 238
                    (
                        12_199,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg6c 268
                    (12_818, Input::Pause),                // seg6e 437
                    (12_908, Input::Unpause),              // seg6e 527
                    (
                        13_059,
                        Input::List {
                            person: 274,
                            object: 60,
                        },
                    ), // seg6f 28
                    (
                        13_089,
                        Input::List {
                            person: 274,
                            object: 60,
                        },
                    ), // seg6f 58
                    (
                        13_165,
                        Input::Highlight {
                            person: 274,
                            routine: 4098,
                        },
                    ), // seg6f 134
                    (
                        13_190,
                        Input::Pick {
                            person: 274,
                            routine: 4098,
                        },
                    ), // seg6f 159
                    (13_400, Input::Pause),                // seg6f 369
                    (13_490, Input::Unpause),              // seg6f 459
                    (13_731, Input::Pause),                // seg6f 700
                    (13_791, Input::Unpause),              // seg6f 760
                    (14_032, Input::Pause),                // seg6f 1001
                    (14_122, Input::Unpause),              // seg6f 1091
                    (14_363, Input::Pause),                // seg6f 1332
                    (14_453, Input::Unpause),              // seg6f 1422
                    (14_694, Input::Pause),                // seg6g 3
                    (14_754, Input::Unpause),              // seg6h 23
                    (14_905, Input::Pause),                // seg6h 174
                    (14_995, Input::Unpause),              // seg6h 264
                    // The recording's unpause after this pause (seg6h 595,
                    // update 15326) comes after the last scene: the replay
                    // does not reach it, so it is left out.
                    (15_236, Input::Pause), // seg6h 505
                ],
                answers: &[
                    // The load's dialog, answered with its second button
                    // with no press (as the sims-vm replay answers it).
                    Reply {
                        update: 3,
                        caller: 3,
                        status: 3,
                        pressed: false,
                    },
                ],
                panels: &[],
                asks_trip_at: None,
                leaves_after: None,
                checks: &[
                    (1, [227_245, 1_881_445_567, 60_335_670, 597_042_455]), // seg5d 1
                    (210, [227_364, 277_307_898, 60_335_670, 2_306_945_863]), // seg5d 210
                    (766, [227_830, 2_810_154_990, 60_335_670, 2_306_945_863]), // seg5e 556
                    (1296, [228_180, 8_253_778, 60_335_670, 2_306_945_863]), // seg5f 530
                    (1486, [228_370, 1_077_932_318, 60_335_670, 2_306_945_863]), // seg5g 190
                    (2058, [228_942, 3_759_988_587, 3_173_464_139, 2_306_945_863]), // seg5h 572
                    (2658, [229_362, 2_882_357_512, 3_173_464_139, 1_106_908_973]), // seg5i 600
                    (3168, [229_692, 520_448_035, 3_173_464_139, 1_106_908_973]), // seg5j 510
                    (3478, [230_002, 233_434_888, 3_350_043_423, 1_106_908_973]), // seg5k 310
                    (4278, [230_802, 3_352_003_082, 3_350_043_423, 1_106_908_973]), // seg5l 800
                    (4368, [230_814, 441_483_706, 3_350_043_423, 1_106_908_973]), // seg5m 90
                    (4955, [231_389, 2_189_090_674, 1_311_393_203, 3_437_684_888]), // seg5n 587
                    (5805, [232_089, 3_803_180_958, 308_697_833, 3_437_684_888]), // seg5o 850
                    (6275, [232_559, 2_418_033_696, 1_153_096_541, 3_437_684_888]), // seg5p 470
                    (6430, [232_714, 3_309_796_533, 1_153_096_541, 3_437_684_888]), // seg5q 155
                    (6433, [232_717, 3_552_386_747, 1_153_096_541, 3_437_684_888]), // seg5r 3
                    (7233, [233_337, 2_088_098_102, 734_307_575, 851_232_394]), // seg5s 800
                    (7483, [233_587, 1_709_077_529, 734_307_575, 851_232_394]), // seg5t 250
                    (8583, [234_687, 962_417_685, 734_307_575, 851_232_394]), // seg5u 1100
                    (9013, [234_784, 1_674_565_722, 2_176_287_177, 851_232_394]), // seg5v 430
                    (9111, [234_855, 354_849_369, 2_176_287_177, 851_232_394]), // seg5w 98
                    (9901, [235_495, 496_590_655, 3_488_025_987, 851_232_394]), // seg5x 790
                    (10_631, [236_045, 3_388_023_627, 352_765_429, 851_232_394]), // seg5y 730
                    (10_861, [236_048, 154_671_060, 352_765_429, 851_232_394]), // seg5z 230
                    (11_721, [236_625, 1_494_440_162, 352_765_429, 851_232_394]), // seg6a 860
                    (11_931, [236_835, 2_903_685_255, 352_765_429, 1_592_813_178]), // seg6b 210
                    (
                        12_211,
                        [237_115, 1_740_252_443, 2_363_857_065, 1_592_813_178],
                    ), // seg6c 280
                    (12_381, [237_285, 419_212_084, 2_363_857_065, 1_592_813_178]), // seg6d 170
                    (
                        13_031,
                        [237_845, 1_897_747_578, 2_363_857_065, 1_592_813_178],
                    ), // seg6e 650
                    (
                        14_691,
                        [239_175, 1_666_658_381, 2_363_857_065, 1_592_813_178],
                    ), // seg6f 1660
                    (14_731, [239_177, 12_245_584, 2_363_857_065, 1_592_813_178]), // seg6g 40
                ],
                global_from: None,
            },
        ],
    },
];
