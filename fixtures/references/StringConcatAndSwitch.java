public class StringConcatAndSwitch {
    static final String BLANK_FROM_SWITCH;
    static String staticStr = "init";
    static Object staticObj = "obj";

    static {
        // Forward qualified reads prove ConstantValue emission vs runtime <clinit> fields.
        System.out.println(StringConcatAndSwitch.CV_CHAR);
        System.out.println(StringConcatAndSwitch.CV_COND_CHAR == "B");
        System.out.println(StringConcatAndSwitch.CV_FLOAT_001);
        System.out.println(StringConcatAndSwitch.CV_DOUBLE_1E23);
        System.out.println(StringConcatAndSwitch.CV_NEG_ZERO);
        System.out.println(StringConcatAndSwitch.CV_F32_100);
        System.out.println(StringConcatAndSwitch.CV_F64_1M);
        System.out.println(StringConcatAndSwitch.CV_F32_TIE_EVEN);
        System.out.println(StringConcatAndSwitch.CV_F32_TIE_ODD);
        System.out.println(StringConcatAndSwitch.CV_F64_TIE_EVEN);
        System.out.println(StringConcatAndSwitch.CV_F64_TIE_ODD);
        System.out.println(StringConcatAndSwitch.CV_F32_POW2_25);
        System.out.println(StringConcatAndSwitch.CV_F32_POW2_NEG60);
        System.out.println(StringConcatAndSwitch.CV_F64_POW2_64);
        System.out.println(StringConcatAndSwitch.CV_F32_OPEN_ODD);
        System.out.println(StringConcatAndSwitch.CV_F64_OPEN_ODD);
        System.out.println(StringConcatAndSwitch.CV_TREE_RIGHT);
        System.out.println(StringConcatAndSwitch.CV_TREE_BAL);
        System.out.println(StringConcatAndSwitch.CV_TREE_ASYM);
        System.out.println(StringConcatAndSwitch.NC_NULL_CONCAT);
        System.out.println(StringConcatAndSwitch.NC_OBJ_CONCAT);
        System.out.println(StringConcatAndSwitch.NC_PAREN_ABRUPT);

        // String switch inside static initializer assigning a blank static final field.
        switch (staticStr) {
            case "init":
                BLANK_FROM_SWITCH = "assigned-in-clinit";
                break;
            default:
                BLANK_FROM_SWITCH = "other";
                break;
        }
    }

    static final char CV_CHAR_FIELD = 65;
    static final String CV_CHAR = "" + 'A' + CV_CHAR_FIELD;
    static final String CV_COND_CHAR = "" + (false ? 'A' : 66);
    static final String CV_FLOAT_001 = "" + 0.01f;
    static final String CV_DOUBLE_1E23 = "" + 1e23;
    static final String CV_NEG_ZERO = "" + (-0.0);
    static final String CV_F32_100 = "" + 100.0f;
    static final String CV_F64_1M = "" + 1000000.0;
    static final String CV_F32_TIE_EVEN = "" + 2097152.25f;
    static final String CV_F32_TIE_ODD = "" + 2097152.75f;
    static final String CV_F64_TIE_EVEN = "" + 1125899906842624.25;
    static final String CV_F64_TIE_ODD = "" + 1125899906842624.75;
    static final String CV_F32_POW2_25 = "" + 33554432.0f;
    static final String CV_F32_POW2_NEG60 = "" + 8.6736174e-19f;
    static final String CV_F64_POW2_64 = "" + 1.8446744073709552e19;
    static final String CV_F32_OPEN_ODD = "" + 33554452.0f;
    static final String CV_F64_OPEN_ODD = "" + 1.0000000000000001e23;
    static final String CV_TREE_RIGHT = "a" + ("b" + "c");
    static final String CV_TREE_BAL = ("a" + "b") + ("c" + "d");
    static final String CV_TREE_ASYM = ("a" + "b") + ("c" + "d" + "e");
    static final Object OBJ_INIT = "o";
    static final String NC_NULL_CONCAT = "a" + null;
    static final String NC_OBJ_CONCAT = "" + OBJ_INIT;
    static final String NC_PAREN_ABRUPT = true ? "ok" : ("" + 1 / 0);

    static int sideCounter = 0;

    static String step(String label) {
        sideCounter++;
        System.out.println("step:" + label + ":" + sideCounter);
        return label;
    }

    static String getKey(int which) {
        if (which == 0) {
            return "a";
        }
        return "z";
    }

    static void overloaded(Object o) {
        System.out.println("overload:Object:" + o);
    }

    static void overloaded(String s) {
        System.out.println("overload:String:" + s);
    }

    static void takeObjStr(Object o, String s) {
        System.out.println("pair:" + o + ":" + s);
    }

    static int matchSurrogate(String s) {
        switch (s) {
            case "\uD800":
                return 1;
            case "x\uD800":
                return 2;
            case "\uD83D\uDE00":
                return 3;
            case "\uD801":
                return 4;
            case "\uFFFD":
                return 5;
            case "?":
                return 6;
            default:
                return 0;
        }
    }

    static int matchRecipeSpecials(String s) {
        switch (s) {
            case "p\u0001\u0002\0":
                return 10;
            case "\u0001q\u0002":
                return 20;
            default:
                return -1;
        }
    }

    static int switchDense(String s) {
        switch (s) {
            case "a":
                return 1;
            case "b":
                return 2;
            case "c":
                return 3;
            case "d":
                return 4;
            case "e":
                return 5;
            default:
                return 0;
        }
    }

    static int switchCollisionsAndExtremes(String s) {
        // Collisions: "Aa"/"BB" (2112), "AaAa"/"BBBB"/"AaBB"/"BBAa" (2031744, highest bucket).
        // "polygenelubricants" has hash Integer.MIN_VALUE (-2147483648).
        switch (s) {
            case "polygenelubricants":
                return 1;
            case "":
                return 2;
            case "\0":
                return 3;
            case "a" + "b":
                return 4;
            case "Aa":
                return 5;
            case "BB":
                return 6;
            case "AaAa":
                return 7;
            case "BBBB":
                return 8;
            default:
                return 99;
        }
    }

    static int switchDefaultPositions(String s, int mode) {
        int acc = 0;
        if (mode == 0) {
            // default first, falling through into a case
            switch (s) {
                default:
                    acc += 100;
                case "a":
                    acc += 10;
                    break;
                case "b":
                    acc += 20;
                    break;
            }
        } else if (mode == 1) {
            // default in middle with multiple labels and trailing empty case
            switch (s) {
                case "x":
                case "y":
                    acc += 1;
                    break;
                default:
                    acc += 50;
                    break;
                case "z":
            }
        } else {
            // trailing empty default
            switch (s) {
                case "k":
                    acc += 7;
                    break;
                default:
            }
        }
        return acc;
    }

    static int switchDefaultOnlyDiverging(String s) {
        switch (s) {
            default:
                return 77;
        }
    }

    static void testConstantsAndChar(boolean runtimeFalse) {
        final char fc = 'C';
        final byte fb = 'A';
        final short fs = 'B';
        System.out.println("" + true + false + (byte) -5 + (short) 12 + 'Z' + 42 + 99L);
        System.out.println("" + +'A' + "|" + (char) 65 + "|" + (int) (char) -1.0 + "|" + (int) (char) 70000.0);
        System.out.println("" + (int) (char) (-1.0 / 0.0) + "|" + (int) (char) (1.0 / 0.0) + "|" + (int) (char) (0.0 / 0.0));
        System.out.println("" + (true ? 'A' : 66) + "|" + (false ? 'A' : 66) + "|" + (true ? (byte) 65 : 'B') + "|" + (false ? (byte) 65 : 'B'));
        System.out.println("" + fc + "|" + fb + "|" + fs);
        System.out.println("" + (0.0f / 0.0f) + "|" + (-(0.0f / 0.0f)) + "|" + (0.0 / 0.0) + "|" + (-(0.0 / 0.0)));
        System.out.println("" + (-0.0f) + "|" + (+0.0f) + "|" + (-0.0) + "|" + (+0.0));
        System.out.println("" + (1.0f / 0.0f) + "|" + (-1.0f / 0.0f) + "|" + (1.0 / 0.0) + "|" + (-1.0 / 0.0));
        System.out.println("" + 0.01f + "|" + 0.0001f + "|" + 1e-6 + "|" + 1e23);
        System.out.println("" + 1e-4f + "|" + 1e-3f + "|" + 1e7f + "|" + 9999999.0f);
        System.out.println("" + 1e-4 + "|" + 1e-3 + "|" + 1e7 + "|" + 9999999.0);
        System.out.println("" + 1.4e-45f + "|" + 3.4028235e38f + "|" + 1.17549435e-38f);
        System.out.println("" + 4.9e-324 + "|" + 1.7976931348623157e308 + "|" + 2.2250738585072014e-308);
        System.out.println("" + 0.5 + "|" + 1.5 + "|" + 2.5 + "|" + 0.1f + "|" + 0.1 + "|" + 0.2 + "|" + 0.3);
        System.out.println(NC_NULL_CONCAT + "|" + NC_OBJ_CONCAT + "|" + NC_PAREN_ABRUPT);
        System.out.println(1 + 2 + "x");
        System.out.println("x" + 1 + 2);

        // Unmasked constant lone-surrogate identity and distinction checks.
        System.out.println(("" + '\uD800') == "\uD800");
        System.out.println(("" + '\uD800') != "\uD801");
        System.out.println(("" + '\uD800') != "\uFFFD");
        System.out.println(("" + '\uD800') != "?");

        // Runtime lone-surrogate and assembled-pair verification via String switch.
        String px = runtimeFalse ? "y" : "x";
        String hi = runtimeFalse ? "z" : "\uD83D";
        System.out.println(matchSurrogate(px + '\uD800'));
        System.out.println(matchSurrogate(hi + '\uDE00'));
        System.out.println(matchSurrogate("" + (runtimeFalse ? "\uD801" : "\uD800")));
        System.out.println(matchSurrogate("" + (runtimeFalse ? "\uD800" : "\uD801")));
        System.out.println(matchSurrogate("" + (runtimeFalse ? "?" : "\uFFFD")));
        System.out.println(matchSurrogate("" + (runtimeFalse ? "\uFFFD" : "?")));
        System.out.println(matchSurrogate(px + "!"));

        // Char constant iinc and runtime-LHS shift distance paths.
        int acc = 0;
        acc += 'A';
        acc -= '\u8000';
        System.out.println(acc);
        acc += '\u8001';
        System.out.println(acc);
        int one = runtimeFalse ? 0 : 1;
        long oneL = runtimeFalse ? 0L : 1L;
        System.out.println(one << 'A');
        System.out.println(oneL << '\u0002');
    }

    static void testRuntimeConcatAndCompound(boolean runtimeFalse) {
        boolean bz = !runtimeFalse;
        byte b = -3;
        short sh = 123;
        char ch = 'K';
        int i = 456;
        long l = 789L;
        float f = 0.01f;
        double d = 1e23;
        String s = "mid";
        Object o = "objv";
        Object nullObj = null;

        System.out.println("all:" + bz + "," + b + "," + sh + "," + ch + "," + i + "," + l + "," + f + "," + d + "," + s + "," + o + "," + nullObj + "," + null);
        System.out.println("condNull:" + (runtimeFalse ? null : null));

        // Runtime arithmetic inside + and += must not flatten numeric operands as digits.
        int a = runtimeFalse ? 10 : 1;
        int c = runtimeFalse ? 20 : 2;
        String old = runtimeFalse ? "x" : "old";
        System.out.println(a + c + old);
        System.out.println("x" + (a + c));
        String t1 = old;
        t1 += a + c;
        System.out.println(t1);

        // Unmasked null-to-"null" conversion on empty-RHS runtime concatenation.
        String ns = null;
        ns += "";
        Object no = null;
        no += "";
        String ns2 = null;
        String nr = "" + ns2;
        System.out.println((ns == null) + ":" + (no == null) + ":" + (nr == null));
        switch (ns) {
            case "null":
                System.out.println("ns-is-null-str");
                break;
            default:
                System.out.println("bad");
                break;
        }
        switch (nr) {
            case "null":
                System.out.println("nr-is-null-str");
                break;
            default:
                System.out.println("bad");
                break;
        }
        overloaded(no);
        System.out.println("no:" + no);

        // String += and Object += String on locals, static fields, parens, value/live-stack positions.
        String ls = "old";
        ls += (ls = "new") + "!";
        System.out.println(ls);
        ls += 1 + 2;
        System.out.println(ls);
        overloaded(ls += ":");
        staticStr += "_ext";
        System.out.println(staticStr);
        System.out.println(StringConcatAndSwitch.staticStr += "_q");

        Object lo = "a";
        lo += "b";
        (lo) += "c";
        overloaded(lo += "d");
        takeObjStr(lo += "e", runtimeFalse ? "x" : "y");
        staticObj += "_1";
        StringConcatAndSwitch.staticObj += "_2";
        System.out.println(staticObj);

        // Recipe escaping for \u0001, \u0002, and NUL plus BSM deduplication across repeated shapes.
        String p = runtimeFalse ? "z" : "p";
        String q = runtimeFalse ? "z" : "q";
        System.out.println(matchRecipeSpecials(p + '\u0001' + '\u0002' + '\0'));
        System.out.println(matchRecipeSpecials("\u0001" + q + "\u0002"));
        System.out.println(matchRecipeSpecials("miss"));
        System.out.println(p + ("a" + "b"));
        System.out.println("dup:" + i + ":" + s);
        System.out.println("dup:" + i + ":" + s);

        // Strict left-to-right side-effect order.
        String order = step("A") + "-" + step("B") + "-" + step("C");
        System.out.println(order);

        // 200 vs 201 int operands (200 vs 201 slots), 100 vs 101 long operands (200 vs 202 slots),
        // 101 double operands (202 slots), and 201 separated special constant pieces with distinct head/tail sentinels.
        int n = runtimeFalse ? 2 : 1;
        int headI = runtimeFalse ? 8 : 0;
        int tailI = runtimeFalse ? 7 : 9;
        String i200 = "" + headI + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + tailI;
        String i201 = "" + headI + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n
            + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + n + tailI;
        System.out.println(i200);
        System.out.println(i201);

        long lv = runtimeFalse ? 3L : 2L;
        long headL = runtimeFalse ? 8L : 0L;
        long tailL = runtimeFalse ? 7L : 9L;
        String l100 = "" + headL + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv
            + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv
            + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv
            + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv
            + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + tailL;
        String l101 = "" + headL + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv
            + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv
            + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv
            + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv
            + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + lv + tailL;
        System.out.println(l100);
        System.out.println(l101);

        double dv = runtimeFalse ? 2.5 : 1.5;
        double headD = runtimeFalse ? 8.5 : 0.5;
        double tailD = runtimeFalse ? 7.5 : 9.5;
        String d101 = "" + headD + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv
            + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv
            + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv
            + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv
            + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + dv + tailD;
        System.out.println(d101);

        String u = runtimeFalse ? "b" : "a";
        String uHead = runtimeFalse ? "z" : "H";
        String uTail = runtimeFalse ? "z" : "T";
        String bsm201 = "\u0001" + uHead + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u
            + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + u + "\u0001" + uTail
            + "\u0002";
        System.out.println(bsm201);
    }

    static void testStringSwitchControlFlow(boolean runtimeFalse) {
        System.out.println(BLANK_FROM_SWITCH);

        // Mid-selector assignment with wide locals and unassigned outer local before switch.
        long w1 = 10L;
        double w2 = 2.5;
        int assignedInSwitch;
        String mid;
        switch (mid = getKey(0)) {
            case "a":
                assignedInSwitch = 11;
                System.out.println("mid:" + mid + ":" + w1 + ":" + w2);
                break;
            default:
                assignedInSwitch = 22;
                break;
        }
        System.out.println(assignedInSwitch);

        // Dense tableswitch and collision/extreme lookupswitch including unmatched last-bucket collision.
        System.out.println(
            switchDense("a") + "," + switchDense("b") + "," + switchDense("c") + ","
                + switchDense("d") + "," + switchDense("e") + "," + switchDense("q")
        );
        System.out.println(
            switchCollisionsAndExtremes("polygenelubricants") + ","
                + switchCollisionsAndExtremes("") + ","
                + switchCollisionsAndExtremes("\0") + ","
                + switchCollisionsAndExtremes("ab") + ","
                + switchCollisionsAndExtremes("Aa") + ","
                + switchCollisionsAndExtremes("BB") + ","
                + switchCollisionsAndExtremes("AaAa") + ","
                + switchCollisionsAndExtremes("BBBB") + ","
                + switchCollisionsAndExtremes("AaBB") + ","
                + switchCollisionsAndExtremes("BBAa") + ","
                + switchCollisionsAndExtremes("miss")
        );

        // default positions, fallthrough, multiple labels, trailing empty groups.
        System.out.println(switchDefaultPositions("other", 0) + "," + switchDefaultPositions("a", 0) + "," + switchDefaultPositions("b", 0));
        System.out.println(switchDefaultPositions("x", 1) + "," + switchDefaultPositions("y", 1) + "," + switchDefaultPositions("z", 1) + "," + switchDefaultPositions("w", 1));
        System.out.println(switchDefaultPositions("k", 2) + "," + switchDefaultPositions("other", 2));

        // Nested String switches and String switch inside a loop with break/continue.
        int loopSum = 0;
        for (int i = 0; i < 5; i++) {
            String outer = i == 0 ? "skip" : i == 1 || i == 2 ? "nest" : i == 3 ? "late" : "stop";
            switch (outer) {
                case "skip":
                    loopSum += 1;
                    continue;
                case "nest":
                    switch (i == 1 ? "inner1" : "inner2") {
                        case "inner1":
                            loopSum += 10;
                            break;
                        default:
                            loopSum += 20;
                            break;
                    }
                    break;
                case "stop":
                    loopSum += 100;
                    break;
                default:
                    loopSum += 1000;
                    break;
            }
            if (i == 4) {
                break;
            }
        }
        System.out.println("loopSum:" + loopSum);

        // Empty and default-only String switches on non-null selectors.
        String nonNull = runtimeFalse ? "b" : "a";
        switch (nonNull) {}
        switch (nonNull) {
            default:
        }
        int afterDefaultBreak = 0;
        switch (nonNull) {
            default:
                afterDefaultBreak = 5;
                if (!runtimeFalse) {
                    break;
                }
                afterDefaultBreak = 99;
        }
        System.out.println(afterDefaultBreak);
        System.out.println(switchDefaultOnlyDiverging(nonNull));
    }

    public static void main(String[] args) {
        boolean runtimeFalse = args == null;
        System.out.println("arrNull:" + (runtimeFalse ? args : null));
        System.out.println("arrNonNull:" + (("" + args) != null) + ":" + (("" + args) != "null"));
        testConstantsAndChar(runtimeFalse);
        testRuntimeConcatAndCompound(runtimeFalse);
        testStringSwitchControlFlow(runtimeFalse);
    }
}
