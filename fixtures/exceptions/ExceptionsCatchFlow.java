public class ExceptionsCatchFlow {
    static int check(int value) {
        if (value % 3 == 0) {
            throw new IllegalArgumentException("bad " + value);
        }
        return value;
    }

    static int returns(int value) {
        try {
            return check(value);
        } catch (IllegalArgumentException e) {
            return -1;
        }
    }

    static int returnsEarly(int value) {
        try {
            if (true) {
                return check(value);
            }
        } catch (RuntimeException e) {
            return -2;
        }
        return -3;
    }

    static String loops() {
        StringBuilder text = new StringBuilder();
        outer:
        for (int i = 0; i < 10; i++) {
            try {
                if (i == 4) {
                    continue;
                }
                for (int j = i; ; j++) {
                    try {
                        text.append(check(j)).append(' ');
                        if (j > 7) {
                            break outer;
                        }
                    } catch (IllegalArgumentException e) {
                        if (j == 6) {
                            continue outer;
                        }
                        break;
                    }
                }
                text.append(check(i)).append("; ");
            } catch (RuntimeException e) {
                text.append(e.getMessage()).append("; ");
            }
        }
        return text.toString();
    }

    static long locals(int value) {
        long before = value * 10L;
        int assigned;
        {
            double other = before;
            before = (long) other + 1;
        }
        try {
            long inside = before + check(value);
            assigned = (int) inside;
        } catch (RuntimeException e) {
            String text = e.getMessage();
            assigned = text.length();
            before = -before;
        }
        int after = assigned + 1;
        return before + after;
    }

    static int groups(int value) {
        switch (value) {
            case 1:
                int shared = 5;
            case 2:
                try {
                    shared = check(value + 1);
                } catch (RuntimeException e) {
                    shared = 40;
                }
                return shared;
            case 3:
                try {
                    break;
                } catch (RuntimeException e) {
                    return 1;
                }
            default:
                return 0;
        }
        return 3;
    }

    static int arms(int value) {
        if (value == 1) {
            value = 9;
        } else {
            try {
                value = check(value);
            } catch (RuntimeException e) {
                value = -5;
            }
        }
        return value;
    }

    static int finals(int value) {
        final int once;
        while (true) {
            try {
                once = check(value);
                break;
            } catch (IllegalArgumentException e) {
                return 100;
            }
        }
        return once;
    }

    static int waits(int limit) {
        int count = 0;
        try {
            while (true) {
                count++;
                if (count > limit) {
                    check(limit);
                }
            }
        } catch (RuntimeException e) {
        }
        return count;
    }

    public static void main(String[] args) {
        for (int i = 0; i < 4; i++) {
            System.out.println(returns(i) + " " + returnsEarly(i) + " " + locals(i));
            System.out.println(groups(i) + " " + finals(i) + " " + waits(i * 3) + " " + arms(i));
        }
        System.out.println(loops());
    }
}
