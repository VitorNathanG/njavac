interface CheckedShape {
    int sides();

    default int area(int width) {
        assert width > 0 : "width " + width;
        return width * sides();
    }

    static int check(int value) {
        assert value != 1;
        return value;
    }
}

interface UncheckedShape {
    default String name(int value) {
        assert value > 0 : "unused";
        return "unchecked " + value;
    }
}

class CheckedSquare implements CheckedShape, UncheckedShape {
    public int sides() {
        return 4;
    }
}

public class InterfaceAssertions {
    static void run(CheckedSquare square, int value) {
        try {
            System.out.println(square.area(value));
        } catch (AssertionError e) {
            StackTraceElement frame = e.getStackTrace()[0];
            System.out.println(e + " " + frame.getClassName() + ":" + frame.getLineNumber());
        }
        try {
            System.out.println(CheckedShape.check(value));
        } catch (AssertionError e) {
            System.out.println(e.getMessage());
        }
        System.out.println(square.name(value));
    }

    public static void main(String[] args) {
        ClassLoader loader = InterfaceAssertions.class.getClassLoader();
        loader.setDefaultAssertionStatus(true);
        loader.setClassAssertionStatus("UncheckedShape", false);
        CheckedSquare square = new CheckedSquare();
        for (int value = 0; value < 3; value++) {
            run(square, value);
        }
    }
}
