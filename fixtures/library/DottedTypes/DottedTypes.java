import cabinets.Cabinet;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/** Types with type arguments before a dot. */
public class DottedTypes {
    public static Cabinet<String>.Drawer drawer = Cabinet.texts();
    public static Cabinet<String>.Drawer.Slot slot;
    public static Cabinet<?>.Shelf<? super Integer>[] shelves;
    public static Cabinet<String>.Drawer.Slot$Lid<Long>.Knob knob;
    public static Map<String, Cabinet<List<String>>.Drawer> drawers;
    public static Cabinet.Key<Integer>.Ring ring;
    public static Cabinet.Named<Integer>.Drawer named;

    static Cabinet<String>.Shelf<Integer> shelf(Cabinet<String>.Shelf<Integer> shelf) {
        return shelf;
    }

    static String kind(Cabinet<?>.Drawer drawer) {
        Object content = drawer.content;
        return content instanceof String ? "text" : "other";
    }

    public static void main(String[] args) throws Exception {
        members();
        tests();
        arrays();
        for (String name : new String[] {
            "drawer", "slot", "shelves", "knob", "drawers", "ring", "named"
        }) {
            System.out.println(DottedTypes.class.getField(name).getGenericType());
        }
    }

    static void members() {
        Cabinet<Integer>.Drawer number = Cabinet.numbers();
        number.put(number.content + 1);
        System.out.println(number.content + drawer.content.length());
        slot = drawer.new Slot();
        System.out.println(slot.owner().length());
        knob = drawer.new Slot$Lid<Long>(5L).new Knob();
        System.out.println(knob.text());
        named = new Cabinet.Named<Integer>("named").new Drawer();
        System.out.println(named.content.length());
        System.out.println(shelf(new Cabinet<String>("a").new Shelf<Integer>(3)).item + 1);
        System.out.println(kind(number) + " " + kind(drawer));
        List<Cabinet<String>.Drawer> list = new ArrayList<Cabinet<String>.Drawer>();
        list.add(drawer);
        System.out.println(list.get(0).content.length());
        Cabinet<String>.Drawer polluted = Cabinet.polluted();
        try {
            System.out.println(polluted.content.length());
        } catch (ClassCastException e) {
            System.out.println("no text");
        }
    }

    static void tests() {
        Object value = drawer;
        System.out.println(value instanceof Cabinet<?>.Drawer);
        System.out.println(value instanceof Cabinet<?>.Shelf<?>);
        System.out.println(drawer instanceof Cabinet<String>.Drawer);
        System.out.println(((Cabinet<?>.Drawer) value).content);
        try {
            System.out.println(((Cabinet<?>.Shelf<?>) value).item);
        } catch (ClassCastException e) {
            System.out.println("no shelf");
        }
    }

    static void arrays() {
        Cabinet<?>.Drawer[] both = {Cabinet.texts(), Cabinet.numbers()};
        for (Cabinet<?>.Drawer one : both) {
            System.out.println(one.content);
        }
        Cabinet<?>.Shelf<?>[] empty = new Cabinet<?>.Shelf<?>[2];
        System.out.println(empty.length);
        System.out.println(new Cabinet<?>.Drawer[3][].getClass().getName());
    }
}
