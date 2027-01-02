import drawers.Drawer;

public class ArgumentsBelowPlainClass {
    public static void main(String[] args) {
        // The superclass `Texts` of the raw type has no type parameters and extends
        // `Drawer<String>`.
        Drawer.Low low = new Drawer.Low();
        int value = low.new Part<Integer>(4).value(); // javac: error
        System.out.println(value + 1);
    }
}
