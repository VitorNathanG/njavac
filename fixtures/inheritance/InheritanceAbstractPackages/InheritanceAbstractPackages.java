import shop.Item;
import shop.Label;

public class InheritanceAbstractPackages extends Label {
    public String text() {
        return "main";
    }

    public static void main(String[] args) {
        Label label = new InheritanceAbstractPackages();
        System.out.println(Item.describe(label));
        System.out.println(label.text().length());
    }
}
