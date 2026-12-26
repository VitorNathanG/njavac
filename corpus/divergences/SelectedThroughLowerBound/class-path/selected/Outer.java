package selected;

public class Outer {
    public class Inner {
        public Inner(Number item) {
            System.out.println("Inner " + item);
        }

        public Inner(Object item) {
            System.out.println("Inner of an object");
        }
    }
}
