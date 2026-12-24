public class ExceptionsFinally {
    static String log = "";

    static void log(String text) {
        log += text + " ";
    }

    static int check(int value) {
        if (value % 3 == 0) {
            throw new IllegalArgumentException("bad " + value);
        }
        return value;
    }

    static int completes(int value) {
        int result = 0;
        try {
            result = check(value);
        } finally {
            result += 10;
            log("completes" + result);
        }
        return result;
    }

    static int catches(int value) {
        try {
            return check(value);
        } catch (IllegalArgumentException e) {
            log(e.getMessage());
            if (value == 3) {
                return check(value);
            }
        } finally {
            log("after");
        }
        return -1;
    }

    static int keeps(int value) {
        try {
            return value;
        } finally {
            value = 100;
            log("value" + value);
        }
    }

    static long keepsLong(long value) {
        double half = value / 2.0;
        try {
            return value + 1;
        } finally {
            long other = value * 2;
            double more = half + other;
            log(other + ":" + more);
        }
    }

    static double keepsDouble(double value) {
        try {
            return value / 4;
        } finally {
            value = 0;
        }
    }

    static String keepsBehindClause(String value) {
        try {
            return value + "!";
        } finally {
            try {
                log("" + check(value.length()));
            } catch (IllegalArgumentException e) {
                log("inner");
            }
        }
    }

    static int overrides(int value) {
        try {
            return check(value);
        } finally {
            if (value > 1) {
                return -value;
            }
        }
    }

    static int replaces(int value) {
        try {
            check(value);
        } finally {
            throw new IllegalStateException("from finally " + value);
        }
    }

    /* The clause does not protect the outer block, which runs once. */
    static void throwsBehindClause() {
        try {
            try {
                return;
            } catch (RuntimeException e) {
                log("wrong");
            }
        } finally {
            log("once");
            check(0);
        }
    }

    /* The clause protects the inner block. */
    static int throwsBeforeClause() {
        try {
            try {
                try {
                    return 1;
                } finally {
                    check(0);
                }
            } catch (IllegalArgumentException e) {
                log("caught");
            }
        } finally {
            log("outer");
        }
        return 2;
    }

    static void returnsTwice(int value) {
        try {
            try {
                return;
            } finally {
                if (value == 1) {
                    return;
                }
                check(value);
            }
        } finally {
            log("outer" + value);
        }
    }

    static void nested(int value) {
        try {
            try {
                check(value);
            } finally {
                try {
                    check(value + 1);
                } finally {
                    log("inner" + value);
                }
            }
        } finally {
            log("nested" + value);
        }
    }

    static int withoutCode(int value) {
        try {
            value = check(value);
        } finally {
        }
        try {
        } finally {
            value++;
        }
        try {
            value++;
        } finally {
            if (false) {
                value = 50;
            }
        }
        return value;
    }

    static int inBranch(int value) {
        if (value == 1) {
            value = 9;
        } else {
            try {
            } finally {
                value = -5;
            }
        }
        return value;
    }

    static void run(int method, int value) {
        try {
            Object result = switchOver(method, value);
            log("= " + result);
        } catch (RuntimeException e) {
            log("! " + e.getMessage());
        }
        System.out.println(log);
        log = "";
    }

    static Object switchOver(int method, int value) {
        switch (method) {
            case 0:
                return "" + completes(value);
            case 1:
                return "" + catches(value);
            case 2:
                return "" + keeps(value);
            case 3:
                return keepsLong(value) + " " + keepsDouble(value);
            case 4:
                return keepsBehindClause("ab" + value + (value > 1 ? "c" : ""));
            case 5:
                return "" + overrides(value);
            case 6:
                return "" + replaces(value);
            case 7:
                throwsBehindClause();
                return null;
            case 8:
                return "" + throwsBeforeClause();
            case 9:
                returnsTwice(value);
                return null;
            case 10:
                nested(value);
                return null;
            case 11:
                return "" + withoutCode(value);
            default:
                return "" + inBranch(value);
        }
    }

    public static void main(String[] args) {
        for (int method = 0; method < 13; method++) {
            for (int value = 0; value < 4; value++) {
                run(method, value);
            }
        }
    }
}
