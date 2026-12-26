import members.Items;
import java.io.IOException;

public class IntersectionBounds {
    public static void main(String[] args) {
        System.out.println(Items.comparable().get().compareTo(5));
        System.out.println(Items.texts().get().first() + 1);
        System.out.println(Items.texts().get().first += 2);
        System.out.println(Items.texts().get().second().length());
        System.out.println(Items.texts().value.second().length());
        System.out.println(Items.wild().get().second().length());
        Items.texts().get().sink("sink");

        System.out.println(Items.above().get().name(5));
        System.out.println(Items.above().get().name("text"));
        System.out.println(Items.above().get().twice(5).length());

        try {
            Items.failing().get().fail();
        } catch (IOException e) {
            System.out.println(e.getMessage());
        }
    }
}
