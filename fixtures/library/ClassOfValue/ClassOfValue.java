import java.util.List;
import java.util.ArrayList;
import values.Values;

interface Named {
    default String typeName() {
        return getClass().getSimpleName();
    }
}

class Point implements Named {
    final int x;

    Point(int x) {
        this.x = x;
    }

    public boolean equals(Object other) {
        if (other == null || getClass() != other.getClass()) {
            return false;
        }
        return x == ((Point) other).x;
    }

    public int hashCode() {
        return getClass().hashCode() + x;
    }

    String superName() {
        // The type names `Object`, the superclass, so each class is comparable.
        return super.getClass().getName() + (super.getClass() == String.class);
    }

    class Inner {
        String outerName() {
            return Point.this.getClass().getName() + " " + getClass().getName()
                + (Point.super.getClass() == String.class);
        }
    }
}

class Point3 extends Point {
    Point3(int x) {
        super(x);
    }
}

public class ClassOfValue {
    static int calls;

    static Object count(Object value) {
        calls++;
        return value;
    }

    static String describe(Object value) {
        return value.getClass() == String.class ? "text" : value.getClass().getName();
    }

    public static void main(String[] args) {
        Point point = new Point(1);
        System.out.println(point.equals(new Point(1)) + " " + point.equals(new Point3(1)));
        System.out.println(point.hashCode() == new Point(1).hashCode());
        System.out.println(new Point3(2).superName() + " " + new Point3(2).typeName());
        System.out.println(new Point3(2).new Inner().outerName());
        System.out.println(describe("a") + " " + describe(7) + " " + describe(new long[0][]));

        Integer integer = 7;
        String text = "text";
        Values.number = integer.getClass();
        Values.characters = text.getClass();
        Values.any = point.getClass();
        System.out.println(Values.number + " " + Values.characters + " " + Values.any);
        System.out.println(Values.kind(integer.getClass()));
        System.out.println(Values.kind(text.getClass()));
        System.out.println(Values.kind(Values.some().get().getClass()));
        System.out.println(Values.array(new Integer[0].getClass()));
        System.out.println(Values.array(args.getClass()));
        System.out.println(Values.show(integer.getClass().cast(count(8))));

        Number number = 5L;
        System.out.println(number.getClass() == Long.class);
        System.out.println(number.getClass() != Integer.class);
        List list = new ArrayList();
        System.out.println(list.getClass() == ArrayList.class);
        System.out.println(Values.names.getClass() == list.getClass());
        System.out.println((calls > 0 ? integer : text).getClass().getSimpleName());
        System.out.println((calls > 0 ? integer : number).getClass() == Integer.class);

        class Local {
            boolean isSame(Object other) {
                return getClass() == other.getClass() && other.getClass() == Local.class;
            }
        }
        System.out.println(new Local().isSame(new Local()) + " " + new Local().isSame(text));
        Object anonymous = new Object() {
            public String toString() {
                return getClass().getName();
            }
        };
        System.out.println(anonymous);

        count(1).getClass();
        System.out.println(calls);
        try {
            Object nothing = null;
            nothing.getClass();
        } catch (NullPointerException e) {
            System.out.println("null");
        }
    }
}
