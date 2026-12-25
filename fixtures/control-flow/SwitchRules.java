public class SwitchRules {
    static int calls;

    SwitchRules() {
        calls += 10;
    }

    static int next() {
        return ++calls;
    }

    // A rule that runs into the next one changes the sum, the calls, or the result.
    static int bodies(int key) {
        int sum = 0;
        switch (key) {
            case 0 -> {
            }
            case 1 -> sum += 1;
            case 2, 7 -> {
                if (key == 2) {
                    break;
                }
                sum += 10;
            }
            case 3 -> next();
            case 4 -> new SwitchRules();
            case 5 -> {
                if (true) {
                    return 50;
                }
            }
            case 6 -> throw new IllegalStateException("six");
            default -> sum += 1000;
        }
        return sum + 10000;
    }

    static int defaultFirst(int key) {
        int sum = 0;
        switch (key) {
            default -> sum += 1;
            case 2, 3 -> sum += 10;
        }
        return sum;
    }

    static String strings(String key) {
        String found = "";
        switch (key) {
            // The first two have one hash code.
            case "Aa" -> found += "first";
            case "BB", "C" -> found += "second";
            case "" -> found += "empty";
        }
        return found + ".";
    }

    static int onlyDefault(String key) {
        int sum = 0;
        switch (key) {
            default -> sum += key.length();
        }
        return sum;
    }

    static int jumps() {
        int sum = 0;
        outer:
        for (int i = 0; i < 8; i++) {
            switch (i) {
                case 1 -> {
                    continue;
                }
                case 2, 3 -> {
                    for (;;) {
                        break;
                    }
                    sum += 5;
                }
                case 6 -> {
                    break outer;
                }
                default -> sum += i;
            }
            sum += 100;
        }
        return sum;
    }

    static String cleanup(int key) {
        String log = "";
        try {
            switch (key) {
                case 0 -> {
                    try {
                        log += "a";
                        break;
                    } finally {
                        log += "b";
                    }
                }
                case 1 -> throw new RuntimeException("c");
                default -> log += "d";
            }
            log += "e";
        } catch (RuntimeException e) {
            log += e.getMessage();
        } finally {
            switch (key) {
                case 0 -> log += "f";
                case 1 -> log += "g";
            }
        }
        return log;
    }

    static int nested(int a, int b) {
        int sum = 0;
        switch (a) {
            case 0 -> {
                switch (b) {
                    case 0:
                        sum += 1;
                    case 1:
                        sum += 10;
                }
                sum += 100;
            }
            case 1 -> {
                switch (b) {
                    case 0 -> sum += 2;
                    default -> sum += 20;
                }
                sum += 200;
            }
        }
        return sum;
    }

    static String classes(int key) {
        Object made = null;
        switch (key) {
            case 0 -> {
                class Named {
                    public String toString() {
                        return "named " + key;
                    }
                }
                made = new Named();
            }
            case 1 -> made = new Object() {
                public String toString() {
                    return "anonymous " + key;
                }
            };
            default -> {
                class Named {
                    public String toString() {
                        return "other " + key;
                    }
                }
                made = new Named();
            }
        }
        return made.toString();
    }

    static int assigned(int key) {
        final int value;
        switch (key) {
            case 0 -> value = 3;
            case 1 -> {
                value = 4;
            }
            default -> throw new IllegalArgumentException();
        }
        return value;
    }

    public static void main(String[] args) {
        for (int i = 0; i < 9; i++) {
            if (i != 6) {
                System.out.println(bodies(i) + " " + calls);
            }
        }
        System.out.println(defaultFirst(1) + " " + defaultFirst(2) + " " + defaultFirst(3));
        System.out.println(strings("Aa") + strings("BB") + strings("C") + strings("") + strings("D"));
        System.out.println(onlyDefault("four") + " " + jumps());
        System.out.println(cleanup(0) + " " + cleanup(1) + " " + cleanup(2));
        System.out.println(nested(0, 0) + " " + nested(0, 1) + " " + nested(1, 0) + " " + nested(1, 1));
        System.out.println(classes(0) + ", " + classes(1) + ", " + classes(2));
        System.out.println(assigned(0) + " " + assigned(1));
    }
}
