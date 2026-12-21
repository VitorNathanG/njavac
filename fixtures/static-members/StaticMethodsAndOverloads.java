public class StaticMethodsAndOverloads {
    ;

    static int sideCounter;

    public static byte retByte() {
        return 1 + 2;
    }

    static byte retNegByte() {
        return -128;
    }

    private static short retShort() {
        return 1000 + 234;
    }

    static short retNegShort() {
        return -32768;
    }

    protected static char retChar() {
        return 'A' + 1;
    }

    static int retInt(int a, int b) {
        return a + b;
    }

    static final long retLong(int a, long b, double c) {
        long total = a + b + (long) c;
        if (a > 0) {
            long bonus = 5L;
            return total + bonus;
        }
        return total;
    }

    static float retFloat(int x) {
        return x + 0.5f;
    }

    static float retFloatFromLong(long v) {
        return v;
    }

    static double sumDouble(int a, int b) {
        return a + b;
    }

    static double retDoubleFromLong(long v) {
        return v;
    }

    static boolean retBoolBranch(int a, int b) {
        return a < b && pred(b);
    }

    static boolean pred(int v) {
        sideCounter = sideCounter * 31 + v;
        return v > 0;
    }

    static int fact(int n) {
        if (n <= 1) {
            return 1;
        }
        return n * fact(n - 1);
    }

    static boolean isEven(int n) {
        if (n == 0) {
            return true;
        }
        return isOdd(n - 1);
    }

    static boolean isOdd(int n) {
        if (n == 0) {
            return false;
        }
        return isEven(n - 1);
    }

    static int discardInt(int v) {
        sideCounter += v;
        return v * 2;
    }

    static long discardLong(long v) {
        sideCounter += (int) v;
        return v * 3L;
    }

    static double discardDouble(double v) {
        sideCounter += (int) v;
        return v + 1.25;
    }

    static void guardElseReturn(boolean flag) {
        if (flag) {
            System.out.println(100);
        } else return;
        System.out.println(200);
    }

    static void voidEarlyLoopAndSwitch(int mode) {
        int i = 0;
        while (i < 3) {
            i++;
            if (mode == 1 && i == 2) {
                System.out.println(301);
                return;
            }
        }
        for (int j = 0; j < 2; j++) {
            if (mode == 2 && j == 1) {
                System.out.println(302);
                return;
            }
        }
        switch (mode) {
            case 3:
                System.out.println(303);
                return;
            default:
                System.out.println(304);
                break;
        }
        System.out.println(305);
    }

    static int deadTailOmitted() {
        if (true) {
            return 11;
        } else {
            return 22;
        }
    }

    static int earlyReturnDaDu(boolean c, int k) {
        int b;
        final int x;
        if (c) {
            x = 1;
            return -x;
        } else {
            b = 7;
        }
        x = b;

        final int y;
        while (true) {
            y = 13;
            if (k == 0) {
                return x + y;
            } else {
                break;
            }
        }

        int z;
        switch (k) {
            case 1:
                z = 29;
                break;
            default:
                return x + y + 100;
        }
        return x + y + z;
    }

    static int nestedLeft(int v) {
        return v * 10;
    }

    static long nestedRight(long v) {
        return v * 100L;
    }

    static long combine(int a, long b) {
        return a + b;
    }

    static int main(int x) {
        return x * 3;
    }

    static int pick(byte v) {
        return 1;
    }

    static int pick(short v) {
        return 2;
    }

    static int pick(char v) {
        return 3;
    }

    static int pick(int v) {
        return 4;
    }

    static int pick(long v) {
        return 5;
    }

    static int pick(float v) {
        return 6;
    }

    static int pick(double v) {
        return 7;
    }

    static int pick(boolean v) {
        return 8;
    }

    static int traceArg(int tag) {
        sideCounter = sideCounter * 10 + tag;
        System.out.println(tag);
        return tag;
    }

    static int combineThree(int a, int b, int c) {
        return a * 100 + b * 10 + c;
    }

    static int widenByte(short v) {
        return 10 + v;
    }

    static int widenByte(char v) {
        return 20 + v;
    }

    static int widenToInt(int v) {
        return 25 + v;
    }

    static int widenToInt(long v) {
        return 26 + (int) v;
    }

    static int widenChar(short v) {
        return 30 + v;
    }

    static int widenChar(int v) {
        return 40 + v;
    }

    static long widenToLong(long v) {
        return v + 1000L;
    }

    static float widenToLong(float v) {
        return v + 2000.0f;
    }

    static float widenToFloat(float v) {
        return v + 0.25f;
    }

    static double widenToFloat(double v) {
        return v + 0.75;
    }

    static double widenToDouble(double v) {
        return v + 0.5;
    }

    static float widenLongFloat(float v) {
        return v + 4096.0f;
    }

    static double widenLongFloat(double v) {
        return v + 1.5;
    }

    static double widenFloatDouble(double v) {
        return v * 2.0;
    }

    static double widenLongDouble(double v) {
        return v - 0.5;
    }

    static int multiSpec(int a, long b) {
        return 100 + a + (int) b;
    }

    static int multiSpec(long a, double b) {
        return 200 + (int) a + (int) b;
    }

    static int narrowExcluded(byte v) {
        return 1000 + v;
    }

    static int narrowExcluded(int v) {
        return 2000 + v;
    }

    static int StaticMethodsAndOverloads(int v) {
        return v + 10;
    }

    static int sameName = 9;

    static int sameName() {
        return sameName * 2;
    }

    static void System() {
        sideCounter += 1;
    }

    public static final void main(final String[] args) {
        System.out.println(retByte());
        System.out.println(retNegByte());
        System.out.println(retShort());
        System.out.println(retNegShort());
        System.out.println(retChar());
        System.out.println(retInt(3, 4));
        System.out.println(retLong(2, 10L, 3.5));
        System.out.println(retLong(0, 10L, 3.5));
        System.out.println(retFloat(4));
        System.out.println(retFloatFromLong(-1234567890123L));
        System.out.println(sumDouble(5, 6));
        System.out.println(retDoubleFromLong(9007199254740993L));
        System.out.println(retBoolBranch(1, 2));
        System.out.println(retBoolBranch(3, 2));

        System.out.println(fact(10));
        System.out.println(isEven(12));
        System.out.println(isOdd(11));
        System.out.println(isEven(7));

        discardInt(3);
        discardLong(4L);
        discardDouble(2.0);
        for (discardInt(1), discardLong(2L); sideCounter < 30; discardDouble(5.0)) {
            discardInt(2);
        }
        System.out.println(sideCounter);

        if (pred(3)) {
            System.out.println(1);
        }
        while (pred(-5)) {
            System.out.println(999);
        }
        System.out.println(!pred(-7));
        System.out.println(pred(11) && pred(-13));
        System.out.println(pred(-17) || pred(19));
        System.out.println(pred(23) || pred(99));
        System.out.println(pred(-29) && pred(99));
        System.out.println(pred(31) ? 77 : 88);

        int assignedInArg;
        if (pred(assignedInArg = 37)) {
            System.out.println(assignedInArg);
        }
        System.out.println(sideCounter);

        guardElseReturn(true);
        guardElseReturn(false);
        voidEarlyLoopAndSwitch(1);
        voidEarlyLoopAndSwitch(2);
        voidEarlyLoopAndSwitch(3);
        voidEarlyLoopAndSwitch(4);

        sideCounter = 0;
        System.out.println(combineThree(traceArg(1), traceArg(2), traceArg(3)));
        System.out.println(sideCounter);

        System.out.println(deadTailOmitted());
        System.out.println(earlyReturnDaDu(true, 0));
        System.out.println(earlyReturnDaDu(false, 0));
        System.out.println(earlyReturnDaDu(false, 1));
        System.out.println(earlyReturnDaDu(false, 2));

        boolean c = true;
        boolean d = false;
        System.out.println(combine(nestedLeft(2), nestedRight(3L)));
        System.out.println(combine(c ? nestedLeft(4) : nestedLeft(5), d ? nestedRight(6L) : nestedRight(7L)));

        System.out.println(main(7));
        System.out.println(StaticMethodsAndOverloads.main(8));

        System.out.println(pick((byte) 1));
        System.out.println(pick((short) 1));
        System.out.println(pick('a'));
        System.out.println(pick(1));
        System.out.println(pick(1L));
        System.out.println(pick(1.0f));
        System.out.println(pick(1.0));
        System.out.println(pick(true));
        System.out.println(widenByte((byte) -5));
        System.out.println(widenToInt((byte) -6));
        System.out.println(widenToLong((byte) -7));
        System.out.println(widenToFloat((byte) -8));
        System.out.println(widenToDouble((byte) -9));
        System.out.println(widenToInt((short) -12));
        System.out.println(widenToLong((short) -13));
        System.out.println(widenToFloat((short) -14));
        System.out.println(widenToDouble((short) -15));
        System.out.println(widenChar((char) 40000));
        System.out.println(widenToLong((char) 40001));
        System.out.println(widenToFloat((char) 40002));
        System.out.println(widenToDouble((char) 40003));
        System.out.println(widenToLong(-16));
        System.out.println(widenToFloat(-17));
        System.out.println(widenToDouble(-18));
        System.out.println(widenLongFloat(-9000000000L));
        System.out.println(widenFloatDouble(-3.25f));
        System.out.println(widenLongDouble(123456789012345L));
        System.out.println(multiSpec(1, 2));
        System.out.println(multiSpec(1L, 2));
        System.out.println(narrowExcluded(1));
        System.out.println(narrowExcluded((byte) 1));

        int String = 42;
        System.out.println(String);

        System.out.println(StaticMethodsAndOverloads(7));
        System.out.println(StaticMethodsAndOverloads.StaticMethodsAndOverloads(9));
        System.out.println(sameName + sameName());

        System();
        System: {
            System.out.println(sideCounter);
            if (true) {
                break System;
            }
        }
    }
}
