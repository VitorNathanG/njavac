class Failure extends Exception {
    private final int code;

    Failure(int code) {
        super("failure " + code);
        this.code = code;
    }

    int code() {
        return code;
    }
}

class SpecialFailure extends Failure {
    SpecialFailure(int code) {
        super(code);
    }

    public String getMessage() {
        return "special " + super.getMessage() + " " + code();
    }
}

interface Step {
    int run(int value) throws Failure, java.io.IOException;

    default int twice(int value) throws Failure, java.io.IOException {
        return run(run(value));
    }
}

class Checked implements Step {
    private final int limit;

    Checked(int limit) throws Failure {
        if (limit < 0) {
            throw new Failure(limit);
        }
        this.limit = limit;
    }

    public int run(int value) throws SpecialFailure, IllegalStateException {
        if (value > limit) {
            throw new SpecialFailure(value);
        }
        return value + 1;
    }
}

public class ExceptionsDeclared {
    static int check(int value) {
        switch (value) {
            case 0:
                return 10;
            case 1:
                throw new IllegalArgumentException("one");
            default:
                return value;
        }
    }

    static String sign(int value) {
        if (value > 0) {
            return "positive";
        } else if (value < 0) {
            return "negative";
        } else {
            throw new IllegalArgumentException("zero");
        }
    }

    static int first(int[] values, int wanted) {
        for (int i = 0; ; i++) {
            if (i == values.length) {
                throw new IllegalStateException("none");
            }
            if (values[i] == wanted) {
                return i;
            }
        }
    }

    public static void main(String[] args) throws Exception {
        int[] values = {4, 5, 6};
        System.out.println(check(0) + " " + check(7) + " " + sign(3) + " " + sign(-3) + " " + first(values, 6));
        Step step = new Checked(3);
        System.out.println(step.twice(1));
        final int result;
        if (args.length == 0) {
            result = step.run(3);
        } else {
            throw new Failure(1);
        }
        System.out.println(result);
        System.out.println(step.twice(3));
    }
}
