import createdcompared.Shelf;

public class CompareCreatedMembers {
    void run() {
        boolean same = Shelf.ofTexts().new Book() == Shelf.ofNumbers().new Book(); // error: NJS0001
    }
}
