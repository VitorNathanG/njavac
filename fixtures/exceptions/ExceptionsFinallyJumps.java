public class ExceptionsFinallyJumps {
    static StringBuilder log = new StringBuilder();

    static int check(int value) {
        if (value % 5 == 0) {
            throw new IllegalArgumentException("bad " + value);
        }
        return value;
    }

    static void loop() {
        for (int i = 1; i < 9; i++) {
            try {
                if (i == 2) {
                    continue;
                }
                if (i == 7) {
                    break;
                }
                log.append(check(i));
            } catch (IllegalArgumentException e) {
                log.append('!');
                continue;
            } finally {
                log.append('f');
            }
            log.append(' ');
        }
        log.append("end ");
    }

    static int labels(int limit) {
        int count = 0;
        outer:
        while (true) {
            try {
                inner:
                for (int i = 0; ; i++) {
                    try {
                        count++;
                        if (count > limit) {
                            break outer;
                        }
                        switch (i) {
                            case 0:
                                continue;
                            case 1:
                                break;
                            case 2:
                                break inner;
                            default:
                                return -1;
                        }
                        log.append('s');
                    } finally {
                        log.append('i').append(i);
                    }
                }
                log.append('x');
                if (count > 4) {
                    continue outer;
                }
                log.append('y');
            } finally {
                log.append('o');
            }
            log.append('z');
        }
        return count;
    }

    /* A jump in the last block replaces the exception and the value. */
    static int discards() {
        int rounds = 0;
        while (true) {
            try {
                rounds++;
                if (rounds < 3) {
                    check(0);
                }
                for (int i = 0; i < 1; i++) {
                    return -rounds;
                }
                rounds += 10;
            } finally {
                if (rounds < 5) {
                    continue;
                }
                break;
            }
        }
        return rounds;
    }

    static int inSwitch(int value) {
        switch (value) {
            case 0:
                int kept = 5;
                try {
                    break;
                } finally {
                    log.append(kept);
                }
            case 1:
                kept = value;
                try {
                    kept += check(value + 3);
                    return kept;
                } finally {
                    long more = kept * 2L;
                    log.append(more);
                }
            case 2:
                try {
                    kept = check(5);
                } catch (IllegalArgumentException e) {
                    kept = 1;
                } finally {
                    log.append('d');
                }
                return kept;
            default:
                log.append('e');
        }
        return 0;
    }

    static int assigned() {
        int value;
        while (true) {
            try {
                break;
            } finally {
                value = 4;
            }
        }
        final int other;
        label:
        try {
            break label;
        } finally {
            other = value + 1;
        }
        return other;
    }

    static int loopInside(int value) {
        try {
            return check(value);
        } finally {
            for (int i = 0; i < 4; i++) {
                if (i == 1) {
                    continue;
                }
                if (i == 3) {
                    break;
                }
                log.append(i);
            }
        }
    }

    public static void main(String[] args) {
        loop();
        System.out.println(log);
        log.setLength(0);
        for (int i = 0; i < 9; i++) {
            log.append(labels(i)).append(' ');
        }
        System.out.println(log);
        log.setLength(0);
        log.append(discards()).append(' ').append(assigned()).append(' ');
        for (int i = 0; i < 4; i++) {
            log.append(inSwitch(i)).append(' ');
        }
        log.append(loopInside(3));
        try {
            loopInside(5);
        } catch (IllegalArgumentException e) {
            log.append(e.getMessage());
        }
        System.out.println(log);
    }
}
