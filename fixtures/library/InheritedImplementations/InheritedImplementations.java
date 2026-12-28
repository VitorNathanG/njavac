import shops.ItemSink;
import shops.Shop;
import shops.Sink;
import shops.Stock;

public class InheritedImplementations extends Stock {
    // Only the superclass of the class around it gives access to the class of the parameter.
    static class ItemShop extends Shop implements ItemSink {
    }

    public static void main(String[] args) {
        Sink sink = new ItemShop();
        System.out.println(sink.put(new Item()) + " " + sink.put(null));
        try {
            sink.put("text");
        } catch (ClassCastException e) {
            System.out.println("cast");
        }
    }
}
