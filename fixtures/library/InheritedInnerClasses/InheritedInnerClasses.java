import java.util.ArrayList;
import java.util.List;
import trays.Tray;

/** Inner classes that a subclass of a parameterized type inherits. */
public class InheritedInnerClasses extends Tray.Texts {
    public Cup cup = new Cup("outer cup");
    public Cup.Lid[] lids;
    public Pair<? extends Number> pair = new Pair<Integer>("one", 1);
    public static Tray.Numbers.Cup number;

    InheritedInnerClasses() {
        super("outer");
    }

    class Inside extends Tray.Numbers {
        Inside() {
            super("inside");
        }

        void run() {
            Cup own = new Cup(20);
            own.fill(own.content + 1);
            System.out.println(own.owner() + " " + own.content);
            // The name gives the type, and the innermost class the instance.
            InheritedInnerClasses.Cup other = new InheritedInnerClasses.Cup("text");
            System.out.println(other.owner() + " " + other.content.length());
            InheritedInnerClasses.Cup outer = InheritedInnerClasses.this.new Cup("text");
            System.out.println(outer.owner() + " " + cup.content.length());
            number = own;
        }
    }

    @Override
    public String read(Cup cup) {
        return super.read(cup) + "!";
    }

    public Cup copy(Cup from, List<Cup> all) {
        Cup copy = new Cup(from.content);
        all.add(copy);
        return copy;
    }

    static String kind(Object value) {
        return "object";
    }

    static String kind(String value) {
        return "text";
    }

    static String kind(Class<Tray.Cup> value) {
        return "class";
    }

    public static void main(String[] args) throws Exception {
        InheritedInnerClasses tray = new InheritedInnerClasses();
        tray.new Inside().run();
        System.out.println(number.content + 1);
        Tray.Texts texts = tray;
        System.out.println(texts.read(tray.cup));
        List<Cup> all = new ArrayList<Cup>();
        System.out.println(tray.copy(tray.cup, all).content.length() + all.get(0).content.length());
        System.out.println(tray.cup.new Lid().below().length());
        System.out.println(tray.pair.first.length() + tray.pair.second.intValue());
        System.out.println(kind(tray.cup.content) + " " + kind(number.content));
        System.out.println(kind(Cup.class) + " " + Tray.Texts.Cup.class.getName());
        System.out.println(Cup.fill(5) + ", " + Tray.Texts.Cup.fill(6));
        polluted(tray);
        Class<?> type = InheritedInnerClasses.class;
        for (String name : new String[] {"cup", "lids", "pair", "number"}) {
            System.out.println(type.getField(name).getGenericType());
        }
        System.out.println(type.getMethod("copy", Tray.Cup.class, List.class).toGenericString());
    }

    static void polluted(InheritedInnerClasses tray) {
        Object value = new Tray.Numbers("numbers").new Cup(7);
        Cup cup = (Cup) value;
        try {
            System.out.println(cup.content.length());
        } catch (ClassCastException e) {
            System.out.println("no text");
        }
    }
}
