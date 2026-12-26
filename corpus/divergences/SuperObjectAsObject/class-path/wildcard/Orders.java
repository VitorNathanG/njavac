package wildcard;

import java.util.Comparator;

public class Orders {
    public static Comparator<? super Object> any() { return null; }
    public static String over(Object o) { return "Object"; }
    public static String over(Comparator<Object> c) { return "Comparator<Object>"; }
}
