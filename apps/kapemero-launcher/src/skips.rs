//! Safe GPU-ms skip lists (hashes verified in `rx580/skip/*`). They never include ScreenProbes or Clear passes.

pub const SKIP_CABLESHADOW: &[&str] = &[
    "7eefb872d56bb1d8",
    "32c5e0e62380b489",
    "eab4a88c7de802ef",
    "8c5512c9589ff899",
    "4c7bfa5c7bc65187",
    "fc5d110dd4d27520",
];
pub const SKIP_FARSHADOW: &[&str] = &[
    "0275bde6a28e48ad", "08ef61b38bdc988b", "1250dc0656b3c091", "17829ac71aab4e8d",
    "221925bf9ed4e06e", "22f3f0f74693bff9", "3e55d5ea47dbcfb1", "43ce3255529b200a",
    "534b3645dd344ab2", "58eaf4a171102e0a", "693d1d787d4a22eb", "7ec122fc9eedf367",
    "7f2808ba4a8ce8ad", "813783478ebb80e6", "881646f629ed5b13", "9701445db7a7e2f9",
    "9ad3577822ed8af2", "a0544eac81df1fc8", "a1b20bc47e3c9597", "a1e563ed5a217ebb",
    "a41f0b553a07e79d", "a96bb7e19625fc8d", "afeea48bbb9913ad", "b0f711280e298008",
    "b1e1f8b58b12a8bb", "b261b29557774953", "ba263b6ab4b6d619", "c256ba4a5ae07ebe",
    "c2d3fdeffa839418", "d2f4f8e0e2610d8c", "d4c32d1ea3b676be", "d50c03da6d935d87",
    "e3060eb595e4972e", "e8c962358d862e3f", "e9c39e7efe3c508d", "f656e96a62bb116b",
    "f802d53d26885280", "fb515ca95d694c18", "ff6a098566877642", "ffd9788ba9fec033",
];
pub const SKIP_FOGVOL: &[&str] = &[
    "04be1ad677ff1627", "08055d95e9ee79c0", "1a90e86251be0059", "2c2075d881142585",
    "34d88edf583f3778", "4edee813f2d43b22", "68029c67dca01425", "731a39171b568298",
    "738d38d6515d3176", "7ddd1b511732d145", "80bdad8d1c7d2579", "914e86141fa3b37f",
    "9381f54ec01b7adb", "a3d1a26ad0c8c2cd", "b7de1a805fbbac3c", "ce2378e5e8711aad",
    "e10bafd88a7467ad", "eac3d51050d9cc0c", "f1bebc473f4923fc",
];
pub const SKIP_DOF: &[&str] = &[
    "03c01507703d7449", "05e074ad67e0d6d6", "0606143b82b98517", "0e0a8a266fe79a4a",
    "119ee96f602f1668", "139e01b0f71621d9", "1e39de85388c6540", "291822a279c07067",
    "2b17036bf3a1d615", "2d6aa72e59ad512f", "2da18cc9fbbe9a91", "317f9d22d946ff2e",
    "3ae51cc2b30eae9f", "3c196d81eca7ff15", "3cccb80149e39e5c", "3e899614f7e93280",
    "41f021c4e168e70b", "445c61b3089eb8f0", "44fdeb707f882b7d", "49460c1d1b5fafa0",
    "625d0224090f4914", "647443e8b7b68415", "6aa0d2e1c65940f3", "6f3102255ddcda63",
    "71467c35bb721a24", "71a05a51672e23a0", "7c4002c5baa28f33", "7e96471a390eb947",
    "8bdf68156179f2a0", "acf14a70f37fb012", "b208a056b297b48d", "baa527de08d002bf",
    "d6c823b136947b10", "de1e54522d2b85a0", "dff23b06e1a65b77", "e080e6a7cfb63a5b",
    "e14f4a9c5aab3a3e", "e3730d3d043e0d90", "eb0509de8210a2ee", "eeed5064d5ad1c77",
    "f0aa2b1e79275592", "f58ee91807dce901", "f79824724d8e2daf", "f83f0ca30c60c3ac",
    "f8a6133bfedc5759", "f8e2389f6320108d",
];
