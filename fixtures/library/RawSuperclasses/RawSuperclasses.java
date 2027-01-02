import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import racks.Rack;

/** Source classes with raw superclasses that declare fields, constructors and inner classes. */
public class RawSuperclasses {
    static String kind(Object value) {
        return "object";
    }

    static String kind(Number value) {
        return "number";
    }

    static String kind(Integer value) {
        return "integer";
    }

    static class Tens extends Rack {
        Tens(Number top) throws IOException {
            super(top, new ArrayList());
            rest.add("any object");
        }

        @Override
        protected Integer next(Number value) {
            return value.intValue() * 10;
        }

        // The type parameter of the method is erased too.
        @Override
        public Number pass(Number value) {
            return super.pass(value).intValue() + 1;
        }

        /** The enclosing instance is `this`. */
        class Low extends Shelf {
            Low() {
                super(1);
            }

            @Override
            public Number held() {
                return super.held().intValue() + held.intValue() + top.intValue();
            }
        }

        String rest() {
            List values = rest;
            return values + kind(rest.get(0)) + count + label(this.top);
        }
    }

    static class Hundreds extends Tens {
        Hundreds() throws IOException {
            super(2);
        }

        @Override
        protected Integer next(Number value) {
            return super.next(value) * 10;
        }
    }

    static class Outside extends Rack.Shelf {
        Outside(Rack rack) {
            rack.super(2);
        }
    }

    static class Labeled extends Rack.Box {
        Labeled(Rack rack, Object content) {
            rack.super(content);
        }

        String text() {
            return kind(content) + kind(owner()) + content + owner();
        }
    }

    public static void main(String[] args) throws IOException {
        Tens tens = new Tens(1);
        System.out.println(tens.run() + kind(tens.run()) + kind(tens.next(3)) + tens.top);
        System.out.println(tens.pass(2.5) + " " + tens.rest() + " " + Tens.count + Tens.label(1));
        Rack rack = new Hundreds();
        System.out.println(rack.run() + " " + rack.pass(7));
        Tens.Low low = tens.new Low();
        System.out.println(low.held() + " " + low.held + " " + Tens.Low.name());
        Outside outside = new Outside(rack);
        System.out.println(outside.held() + kind(outside.held) + Outside.name());
        System.out.println(new Labeled(rack, "text").text());
        Rack anonymous = new Rack(3, null) {
            @Override
            protected Number next(Number value) {
                return -value.intValue();
            }
        };
        System.out.println(anonymous.run() + " " + anonymous.pass(4) + " " + Rack.count);
        Rack<Integer> numbers = tens;
        int top = numbers.run();
        System.out.println(top + 1);
        try {
            System.out.println(new Tens(null).top);
        } catch (IOException expected) {
            System.out.println(expected.getMessage());
        }
    }
}
