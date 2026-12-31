/** Jumps whose target is the code that follows them anyway. */
public class JumpsToNextStatement {
    static String log = "";

    static boolean note(String text, boolean value) {
        log += text;
        return value;
    }

    static int lastBreaks(int key) {
        int result = 0;
        switch (key) {
            case 1:
                result = 10;
                break;
            case 2:
                break;
            case 3:
                break;
            default:
                break;
        }
        L: {
            result++;
            break L;
        }
        while (key > 0) {
            result += key;
            break;
        }
        return result;
    }

    static int continues(int n) {
        int count = 0;
        do {
            if (n % 2 == 0) {
            } else {
                continue;
            }
        } while (--n > 0);
        for (int i = 0; i < 4; i++) {
            if (i == 2) {
                count += 10;
                continue;
            } else {
                count++;
                continue;
            }
        }
        return count + n;
    }

    /** Only one of the paths to the end of the statement assigns `x`. */
    static int partlyAssigned(boolean c) {
        int x;
        if (c || (x = 1) > 0) {
        } else {
        }
        if (c && (x = 2) > 0) {
        } else {
        }
        x = 3;
        return x;
    }

    static int protectedCode(int n) {
        try {
            L: {
                break L;
            }
        } catch (RuntimeException e) {
            n = -1;
        }
        L: try {
            break L;
        } finally {
            n += 5;
        }
        M: try {
            n += 10 / n;
            break M;
        } catch (ArithmeticException e) {
            n = 100;
            break M;
        } finally {
        }
        return n;
    }

    static String values(boolean a, boolean b) {
        String text = a ? "x" : "y";
        boolean both = a && b;
        if (note("1", a) || note("2", b)) {
        } else {
            ;
        }
        return text + both;
    }

    public static void main(String[] args) {
        for (int i = 0; i < 5; i++) {
            System.out.println(lastBreaks(i));
            System.out.println(continues(i));
        }
        System.out.println(partlyAssigned(true) + partlyAssigned(false));
        System.out.println(protectedCode(1));
        System.out.println(protectedCode(-5));
        System.out.println(values(true, false) + values(false, true) + values(true, true));
        System.out.println(log);
    }
}
