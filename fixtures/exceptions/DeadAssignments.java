/** Assignments that never run before a clause that assigns the same variable. */
public class DeadAssignments {
    static int calls;
    final int field;

    DeadAssignments() {
        try {
            if (false) {
                field = 1;
                while (true) {
                }
            }
            throw new IllegalStateException("field");
        } catch (IllegalStateException e) {
            field = 2;
            System.out.println(e.getMessage() + " " + field);
        }
    }

    static int step() {
        calls++;
        if (calls % 3 == 0) {
            throw new IllegalStateException("call " + calls);
        }
        return calls;
    }

    static int caught() {
        final int value;
        try {
            if (false) {
                value = 1;
                while (true) {
                    step();
                }
            }
            step();
            step();
            step();
            return -1;
        } catch (IllegalStateException e) {
            value = calls;
        }
        return value;
    }

    static int finished() {
        final int value;
        try {
            if (false) {
                value = 1;
                for (;;) {
                }
            }
            step();
        } finally {
            value = 20 + calls;
        }
        return value;
    }

    static int asserted() {
        final int value;
        try {
            assert true : (value = 1);
            while (true) {
                step();
            }
        } catch (IllegalStateException e) {
            value = 30 + calls;
        }
        return value;
    }

    static int returned() {
        final int value;
        try {
            if (false) {
                return (value = 1) / calls;
            }
            while (true) {
                step();
            }
        } catch (IllegalStateException e) {
            value = 40 + calls;
        }
        return value;
    }

    static int left() {
        final int value;
        try {
            block:
            {
                if (false) {
                    value = 1;
                    break block;
                }
            }
            while (true) {
                step();
            }
        } catch (IllegalStateException e) {
            value = 50 + calls;
        }
        return value;
    }

    static int captured() {
        int value;
        try {
            if (false) {
                value = 1;
                while (true) {
                }
            }
            throw new IllegalStateException();
        } catch (IllegalStateException e) {
            value = 60;
        }
        class Reader {
            int read() {
                return value + 1;
            }
        }
        return new Reader().read();
    }

    public static void main(String[] args) {
        System.out.println(new DeadAssignments().field);
        System.out.println(caught());
        System.out.println(finished());
        System.out.println(asserted());
        System.out.println(returned());
        System.out.println(left());
        System.out.println(captured());
    }
}
